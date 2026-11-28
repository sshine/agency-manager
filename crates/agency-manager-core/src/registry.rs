//! The `agency.toml` registry, schema 2.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use toml_edit::{DocumentMut, Item, Table, value};

use crate::error::{Error, Result};
use crate::kind::Kind;
use crate::repo::normalize_skill_path;
use crate::skill::validate_name;

/// The registry format version.
pub const SCHEMA: u32 = 2;

/// Where an asset's content comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// A resolved upstream asset pinned to one revision.
    Vendored {
        repo: String,
        path: String,
        branch: String,
        rev: String,
    },
    /// A declared upstream repository that has not resolved into assets yet.
    ///
    /// A repository is kept when it contains no assets, or when it is
    /// unreachable, so a later retry can resolve it. The declaration lives in
    /// the section of the kind it was added for.
    Repo {
        repo: String,
        path: String,
        branch: Option<String>,
        rev: Option<String>,
        /// Resolution information, such as "no skills found".
        status: Option<String>,
        /// Why resolution failed, if it did.
        error: Option<String>,
    },
    Authored,
}

impl Origin {
    pub fn is_vendored(&self) -> bool {
        matches!(self, Self::Vendored { .. })
    }

    pub fn is_repo(&self) -> bool {
        matches!(self, Self::Repo { .. })
    }
}

/// One declared asset.
///
/// The section key is the id. `name` is the logical name and is only present
/// when the id was disambiguated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub kind: Kind,
    pub id: String,
    pub name: Option<String>,
    pub source: String,
    pub origin: Origin,
}

impl Entry {
    pub fn vendored(
        kind: Kind,
        id: impl Into<String>,
        source: impl Into<String>,
        repo: impl Into<String>,
        path: impl Into<String>,
        branch: impl Into<String>,
        rev: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            id: id.into(),
            name: None,
            source: source.into(),
            origin: Origin::Vendored {
                repo: repo.into(),
                path: path.into(),
                branch: branch.into(),
                rev: rev.into(),
            },
        }
    }

    pub fn authored(kind: Kind, id: impl Into<String>, source: impl Into<String>) -> Self {
        Self {
            kind,
            id: id.into(),
            name: None,
            source: source.into(),
            origin: Origin::Authored,
        }
    }

    /// Declare a repository before (or without) resolving it into assets.
    #[allow(clippy::too_many_arguments)]
    pub fn repo_declaration(
        kind: Kind,
        id: impl Into<String>,
        source: impl Into<String>,
        repo: impl Into<String>,
        path: impl Into<String>,
        branch: Option<String>,
        rev: Option<String>,
        status: Option<String>,
    ) -> Self {
        Self {
            kind,
            id: id.into(),
            name: None,
            source: source.into(),
            origin: Origin::Repo {
                repo: repo.into(),
                path: path.into(),
                branch,
                rev,
                status,
                error: None,
            },
        }
    }

    /// Record the logical name when it differs from the id.
    pub fn with_name(mut self, name: Option<String>) -> Self {
        self.name = name;
        self
    }

    /// The upstream name the asset was discovered as.
    pub fn logical_name(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.id)
    }

    /// `kind/id`, as shown in ambiguity errors and install reports.
    pub fn label(&self) -> String {
        format!("{}/{}", self.kind, self.id)
    }

    pub fn rev(&self) -> Option<&str> {
        match &self.origin {
            Origin::Vendored { rev, .. } => Some(rev),
            Origin::Repo { .. } | Origin::Authored => None,
        }
    }

    /// Whether this entry is a resolved asset rather than a repository
    /// declaration.
    pub fn is_skill(&self) -> bool {
        !self.origin.is_repo()
    }

    pub fn is_repo(&self) -> bool {
        self.origin.is_repo()
    }

    pub fn is_vendored(&self) -> bool {
        self.origin.is_vendored()
    }

    /// The upstream repository for both resolved and unresolved entries.
    pub fn repo(&self) -> Option<&str> {
        match &self.origin {
            Origin::Vendored { repo, .. } | Origin::Repo { repo, .. } => Some(repo),
            Origin::Authored => None,
        }
    }

    /// The path inside the repository for both resolved and unresolved entries.
    pub fn repo_path(&self) -> Option<&str> {
        match &self.origin {
            Origin::Vendored { path, .. } | Origin::Repo { path, .. } => Some(path),
            Origin::Authored => None,
        }
    }

    /// A repository's non-error resolution status, such as "no assets found".
    pub fn repo_status(&self) -> Option<&str> {
        match &self.origin {
            Origin::Repo { status, .. } => status.as_deref(),
            _ => None,
        }
    }

    /// Why a repository declaration failed to resolve.
    pub fn repo_error(&self) -> Option<&str> {
        match &self.origin {
            Origin::Repo { error, .. } => error.as_deref(),
            _ => None,
        }
    }
}

/// The parsed registry plus the `toml_edit` document used to write it back.
#[derive(Debug)]
pub struct Registry {
    path: PathBuf,
    schema: u32,
    entries: BTreeMap<(Kind, String), Entry>,
    doc: DocumentMut,
}

impl Registry {
    /// Load `agency.toml`, preserving comments and formatting for later writes.
    pub fn load(path: &Path) -> Result<Self> {
        let content = std::fs::read_to_string(path).map_err(|_| {
            Error::NotFound(format!(
                "{} (run `agency-manager init` first)",
                path.display()
            ))
        })?;
        let doc = content
            .parse::<DocumentMut>()
            .map_err(|e| Error::Toml(e.to_string()))?;

        let schema = match doc.get("schema") {
            Some(item) => item
                .as_integer()
                .ok_or_else(|| Error::Toml("schema must be an integer".to_string()))?
                as u32,
            None => 1,
        };
        if schema != SCHEMA {
            return Err(Error::Toml(format!(
                "unsupported schema version {schema}; agency-manager reads schema {SCHEMA}"
            )));
        }

        let mut entries = BTreeMap::new();
        for kind in Kind::ALL {
            let Some(item) = doc.get(kind.section()) else {
                continue;
            };
            let table = item
                .as_table()
                .ok_or_else(|| Error::Toml(format!("`{}` must be a table", kind.section())))?;
            for (id, item) in table.iter() {
                let entry = parse_entry(kind, id, item)?;
                entries.insert((kind, id.to_string()), entry);
            }
        }

        Ok(Self {
            path: path.to_path_buf(),
            schema,
            entries,
            doc,
        })
    }

    /// An empty in-memory registry, before the first save.
    pub fn empty(path: &Path) -> Self {
        let mut doc = DocumentMut::new();
        doc.insert("schema", value(i64::from(SCHEMA)));
        for kind in Kind::ALL {
            doc.insert(kind.section(), Item::Table(Table::new()));
        }
        Self {
            path: path.to_path_buf(),
            schema: SCHEMA,
            entries: BTreeMap::new(),
            doc,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn schema(&self) -> u32 {
        self.schema
    }

    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.entries.values()
    }

    /// Every registered id, paired with its kind.
    pub fn names(&self) -> Vec<(Kind, String)> {
        self.entries.keys().cloned().collect()
    }

    pub fn get(&self, kind: Kind, id: &str) -> Option<&Entry> {
        self.entries.get(&(kind, id.to_string()))
    }

    pub fn contains(&self, kind: Kind, id: &str) -> bool {
        self.entries.contains_key(&(kind, id.to_string()))
    }

    /// Resolve one query to an entry.
    ///
    /// An exact id match wins. Otherwise a unique logical name match wins.
    /// Anything else that matches more than one entry is an ambiguity that the
    /// caller can fix with `--kind`.
    pub fn resolve(&self, query: &str, kinds: &[Kind]) -> Result<&Entry> {
        let matches_kind = |entry: &&Entry| kinds.is_empty() || kinds.contains(&entry.kind);

        let exact: Vec<&Entry> = self
            .entries
            .values()
            .filter(|entry| entry.id == query && matches_kind(entry))
            .collect();
        match exact.len() {
            1 => return Ok(exact[0]),
            0 => {}
            _ => return Err(ambiguous(query, &exact)),
        }

        let by_name: Vec<&Entry> = self
            .entries
            .values()
            .filter(|entry| entry.logical_name() == query && matches_kind(entry))
            .collect();
        match by_name.len() {
            1 => Ok(by_name[0]),
            0 => Err(Error::NotFound(format!("asset '{query}'"))),
            _ => Err(ambiguous(query, &by_name)),
        }
    }

    /// Resolve a list of queries, where an empty list means every entry of the
    /// selected kinds.
    pub fn select(&self, names: &[String], kinds: &[Kind]) -> Result<Vec<&Entry>> {
        if names.is_empty() {
            return Ok(self
                .entries
                .values()
                .filter(|entry| kinds.is_empty() || kinds.contains(&entry.kind))
                .collect());
        }
        names.iter().map(|name| self.resolve(name, kinds)).collect()
    }

    /// Insert or replace an entry.
    pub fn insert(&mut self, entry: Entry) -> Result<()> {
        validate_name(&entry.id)?;
        validate_source(&entry.source)?;
        if let Some(name) = &entry.name {
            validate_logical_name(name)?;
        }

        ensure_sections(&mut self.doc)?;
        let table = entry_table(&entry);
        let section = self
            .doc
            .get_mut(entry.kind.section())
            .and_then(Item::as_table_mut)
            .ok_or_else(|| Error::Toml(format!("`{}` must be a table", entry.kind.section())))?;
        section.insert(&entry.id, Item::Table(table));

        self.entries.insert((entry.kind, entry.id.clone()), entry);
        Ok(())
    }

    /// Remove an entry, returning it if it existed.
    pub fn remove(&mut self, kind: Kind, id: &str) -> Option<Entry> {
        if let Some(section) = self
            .doc
            .get_mut(kind.section())
            .and_then(Item::as_table_mut)
        {
            section.remove(id);
        }
        self.entries.remove(&(kind, id.to_string()))
    }

    /// Update a vendored entry's revision.
    pub fn set_rev(&mut self, kind: Kind, id: &str, rev: &str) -> Result<()> {
        let entry = self
            .entries
            .get_mut(&(kind, id.to_string()))
            .ok_or_else(|| Error::NotFound(format!("{kind} '{id}'")))?;
        match &mut entry.origin {
            Origin::Vendored { rev: pinned, .. } => *pinned = rev.to_string(),
            Origin::Repo { .. } => {
                return Err(Error::Invalid(format!(
                    "repository '{id}' has not resolved into a {kind}"
                )));
            }
            Origin::Authored => {
                return Err(Error::Invalid(format!(
                    "{kind} '{id}' is authored and has no revision"
                )));
            }
        }
        self.set_field(kind, id, "rev", rev)
    }

    /// Update a vendored entry's branch.
    pub fn set_branch(&mut self, kind: Kind, id: &str, branch: &str) -> Result<()> {
        validate_branch(branch)?;
        let entry = self
            .entries
            .get_mut(&(kind, id.to_string()))
            .ok_or_else(|| Error::NotFound(format!("{kind} '{id}'")))?;
        match &mut entry.origin {
            Origin::Vendored {
                branch: recorded, ..
            } => *recorded = branch.to_string(),
            Origin::Repo { .. } => {
                return Err(Error::Invalid(format!(
                    "repository '{id}' has not resolved into a {kind}"
                )));
            }
            Origin::Authored => {
                return Err(Error::Invalid(format!(
                    "{kind} '{id}' is authored and has no branch"
                )));
            }
        }
        self.set_field(kind, id, "branch", branch)
    }

    /// Record what a repository declaration resolved to, or why it failed.
    pub fn set_repo_resolution(
        &mut self,
        kind: Kind,
        id: &str,
        branch: Option<&str>,
        rev: Option<&str>,
        status: Option<&str>,
        error: Option<&str>,
    ) -> Result<()> {
        let entry = self
            .entries
            .get_mut(&(kind, id.to_string()))
            .ok_or_else(|| Error::NotFound(format!("repository '{id}'")))?;
        match &mut entry.origin {
            Origin::Repo {
                branch: recorded_branch,
                rev: recorded_rev,
                status: recorded_status,
                error: recorded_error,
                ..
            } => {
                if let Some(branch) = branch {
                    validate_branch(branch)?;
                    *recorded_branch = Some(branch.to_string());
                }
                if let Some(rev) = rev {
                    *recorded_rev = Some(rev.to_string());
                }
                *recorded_status = status.map(str::to_string);
                *recorded_error = error.map(str::to_string);
            }
            Origin::Vendored { .. } | Origin::Authored => {
                return Err(Error::Invalid(format!(
                    "'{id}' is not a repository declaration"
                )));
            }
        }

        let section = self
            .doc
            .get_mut(kind.section())
            .and_then(Item::as_table_mut)
            .ok_or_else(|| Error::Toml(format!("`{}` must be a table", kind.section())))?;
        let table = section
            .get_mut(id)
            .and_then(Item::as_table_mut)
            .ok_or_else(|| Error::Toml(format!("missing table for repository '{id}'")))?;
        set_optional(table, "branch", branch);
        set_optional(table, "rev", rev);
        set_optional(table, "status", status);
        set_optional(table, "error", error);
        Ok(())
    }

    fn set_field(&mut self, kind: Kind, id: &str, field: &str, text: &str) -> Result<()> {
        let section = self
            .doc
            .get_mut(kind.section())
            .and_then(Item::as_table_mut)
            .ok_or_else(|| Error::Toml(format!("`{}` must be a table", kind.section())))?;
        let table = section
            .get_mut(id)
            .and_then(Item::as_table_mut)
            .ok_or_else(|| Error::Toml(format!("missing table for {kind} '{id}'")))?;
        table.insert(field, value(text.to_string()));
        Ok(())
    }

    /// Write the registry atomically.
    pub fn save(&self) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
            let mut temp = tempfile::NamedTempFile::new_in(parent)?;
            use std::io::Write;
            temp.write_all(self.doc.to_string().as_bytes())?;
            temp.flush()?;
            temp.persist(&self.path).map_err(|e| Error::Io(e.error))?;
        } else {
            std::fs::write(&self.path, self.doc.to_string())?;
        }
        Ok(())
    }
}

fn ambiguous(query: &str, candidates: &[&Entry]) -> Error {
    let mut labels: Vec<String> = candidates.iter().map(|entry| entry.label()).collect();
    labels.sort();
    Error::Conflict(format!(
        "'{query}' is ambiguous; candidates: {}; pass --kind",
        labels.join(", ")
    ))
}

fn set_optional(table: &mut Table, key: &str, value: Option<&str>) {
    match value {
        Some(value) => {
            table.insert(key, toml_edit::value(value.to_string()));
        }
        None => {
            table.remove(key);
        }
    }
}

fn ensure_sections(doc: &mut DocumentMut) -> Result<()> {
    if doc.get("schema").is_none() {
        doc.insert("schema", value(i64::from(SCHEMA)));
    }
    for kind in Kind::ALL {
        if doc.get(kind.section()).is_none() {
            doc.insert(kind.section(), Item::Table(Table::new()));
        }
        if doc.get(kind.section()).and_then(Item::as_table).is_none() {
            return Err(Error::Toml(format!("`{}` must be a table", kind.section())));
        }
    }
    Ok(())
}

fn entry_table(entry: &Entry) -> Table {
    let mut table = Table::new();
    table.insert("source", value(entry.source.clone()));
    if let Some(name) = &entry.name {
        table.insert("name", value(name.clone()));
    }
    match &entry.origin {
        Origin::Vendored {
            repo,
            path,
            branch,
            rev,
        } => {
            table.insert("repo", value(repo.clone()));
            table.insert("path", value(path.clone()));
            table.insert("branch", value(branch.clone()));
            table.insert("rev", value(rev.clone()));
        }
        Origin::Repo {
            repo,
            path,
            branch,
            rev,
            status,
            error,
        } => {
            table.insert("kind", value("repository"));
            table.insert("repo", value(repo.clone()));
            table.insert("path", value(path.clone()));
            if let Some(branch) = branch {
                table.insert("branch", value(branch.clone()));
            }
            if let Some(rev) = rev {
                table.insert("rev", value(rev.clone()));
            }
            if let Some(status) = status {
                table.insert("status", value(status.clone()));
            }
            if let Some(error) = error {
                table.insert("error", value(error.clone()));
            }
        }
        Origin::Authored => {}
    }
    table
}

fn parse_entry(kind: Kind, id: &str, item: &Item) -> Result<Entry> {
    validate_name(id)?;
    let table = item
        .as_table()
        .ok_or_else(|| Error::Toml(format!("{kind} '{id}' must be a table")))?;

    let source = required_string(table, id, "source")?;
    validate_source(&source)?;

    let name = optional_string(table, "name");
    if let Some(name) = &name {
        validate_logical_name(name)?;
    }

    let repo = optional_string(table, "repo");
    let path = optional_string(table, "path");
    let branch = optional_string(table, "branch");
    let rev = optional_string(table, "rev");
    let status = optional_string(table, "status");
    let error = optional_string(table, "error");
    let declared_kind = optional_string(table, "kind");
    if let Some(declared_kind) = &declared_kind
        && declared_kind != "repository"
    {
        return Err(Error::Toml(format!(
            "{kind} '{id}' has unknown kind '{declared_kind}'"
        )));
    }
    let declared_repository = declared_kind.as_deref() == Some("repository");

    let any_vendor_field = declared_repository
        || repo.is_some()
        || path.is_some()
        || branch.is_some()
        || rev.is_some();
    if any_vendor_field || source == "vendored" {
        let repo = repo.ok_or_else(|| missing(id, "repo"))?;
        let path = normalize_skill_path(path.as_deref().unwrap_or("."))?;

        // A fully pinned entry is an asset. Anything else is a repository
        // declaration whose resolution failed, has not run yet, or found
        // nothing.
        if !declared_repository
            && status.is_none()
            && error.is_none()
            && let (Some(branch), Some(rev)) = (&branch, &rev)
        {
            validate_branch(branch)?;
            if rev.trim().is_empty() {
                return Err(missing(id, "rev"));
            }
            let entry = Entry::vendored(kind, id, source, repo, path, branch, rev);
            return Ok(entry.with_name(name));
        }

        if let Some(branch) = &branch {
            validate_branch(branch)?;
        }
        let mut entry = Entry::repo_declaration(kind, id, source, repo, path, branch, rev, status);
        if let Origin::Repo {
            error: recorded, ..
        } = &mut entry.origin
        {
            *recorded = error;
        }
        return Ok(entry.with_name(name));
    }

    Ok(Entry::authored(kind, id, source).with_name(name))
}

fn required_string(table: &Table, name: &str, key: &str) -> Result<String> {
    optional_string(table, key).ok_or_else(|| missing(name, key))
}

fn optional_string(table: &Table, key: &str) -> Option<String> {
    table
        .get(key)
        .and_then(Item::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn missing(name: &str, key: &str) -> Error {
    Error::Toml(format!("'{name}' is missing '{key}'"))
}

/// Validate a source directory name below a kind directory.
pub fn validate_source(source: &str) -> Result<()> {
    if source.is_empty()
        || source == "."
        || source == ".."
        || source.contains('/')
        || source.contains('\\')
    {
        return Err(Error::Invalid(format!(
            "source must be a single directory name: {source}"
        )));
    }
    Ok(())
}

/// Validate a logical name stored beside a disambiguated id.
pub fn validate_logical_name(name: &str) -> Result<()> {
    if name.is_empty() || name.len() > 128 || name.contains('/') || name.contains('\\') {
        return Err(Error::Invalid(format!("invalid asset name: {name}")));
    }
    Ok(())
}

pub fn validate_branch(branch: &str) -> Result<()> {
    if branch.is_empty()
        || branch.starts_with('-')
        || branch.contains(char::is_whitespace)
        || branch.contains("..")
    {
        return Err(Error::Invalid(format!("invalid branch: {branch}")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_two_round_trips_all_three_kinds() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("agency.toml");
        std::fs::write(
            &path,
            "# keep me\nschema = 2\n\n[skills.foo]\nsource = \"authored\"\n\n[agents.think]\nsource = \"authored\"\n\n[plugins.turn-timer]\nsource = \"authored\"\n",
        )
        .expect("write");

        let mut registry = Registry::load(&path).expect("load");
        assert_eq!(registry.schema(), 2);
        assert!(registry.get(Kind::Skill, "foo").is_some());
        assert!(registry.get(Kind::Agent, "think").is_some());
        assert!(registry.get(Kind::Plugin, "turn-timer").is_some());

        registry
            .insert(Entry::vendored(
                Kind::Skill,
                "bar",
                "vendored",
                "sshine/skills",
                "bar",
                "main",
                "abc123",
            ))
            .expect("insert");
        registry
            .insert(
                Entry::vendored(
                    Kind::Plugin,
                    "mped-skills-justfile-hygiene",
                    "vendored",
                    "eisbaw/mped-skills",
                    "skills/justfile-hygiene",
                    "main",
                    "abc123",
                )
                .with_name(Some("justfile-hygiene".to_string())),
            )
            .expect("insert plugin");
        registry.save().expect("save");

        let text = std::fs::read_to_string(&path).expect("read");
        assert!(text.starts_with("# keep me\n"));
        assert!(text.contains("[plugins.mped-skills-justfile-hygiene]"));
        assert!(text.contains("name = \"justfile-hygiene\""));

        let reloaded = Registry::load(&path).expect("reload");
        assert_eq!(reloaded.entries().count(), 5);
        let plugin = reloaded
            .get(Kind::Plugin, "mped-skills-justfile-hygiene")
            .expect("plugin");
        assert_eq!(plugin.logical_name(), "justfile-hygiene");
    }

    #[test]
    fn schema_one_is_rejected_without_a_fallback() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("agency.toml");
        std::fs::write(&path, "schema = 1\n\n[skills.foo]\nsource = \"authored\"\n")
            .expect("write");
        let error = Registry::load(&path).expect_err("schema 1");
        assert!(error.to_string().contains("unsupported schema version 1"));
    }

    #[test]
    fn a_repository_declaration_with_a_revision_is_not_mistaken_for_an_asset() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("agency.toml");
        std::fs::write(
            &path,
            "schema = 2\n\n[agents.foo]\nsource = \"vendored\"\nkind = \"repository\"\nrepo = \"sshine/skills\"\npath = \".\"\nbranch = \"main\"\nrev = \"abc123\"\n",
        )
        .expect("write");
        let registry = Registry::load(&path).expect("load");
        assert!(registry.get(Kind::Agent, "foo").expect("entry").is_repo());
    }

    #[test]
    fn exact_id_beats_a_logical_name_and_an_ambiguity_names_the_candidates() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("agency.toml");
        std::fs::write(
            &path,
            "schema = 2\n\n[plugins.foo]\nsource = \"authored\"\n\n[agents.foo]\nsource = \"authored\"\n\n[skills.bar]\nsource = \"authored\"\nname = \"foo\"\n",
        )
        .expect("write");
        let registry = Registry::load(&path).expect("load");

        // The exact id is ambiguous across kinds.
        let error = registry.resolve("foo", &[]).expect_err("ambiguous");
        assert!(error.to_string().contains("agent/foo"));
        assert!(error.to_string().contains("plugin/foo"));

        // --kind narrows it.
        let entry = registry.resolve("foo", &[Kind::Agent]).expect("agent");
        assert_eq!(entry.kind, Kind::Agent);

        // A unique logical name resolves when no id matches.
        std::fs::remove_file(&path).ok();
        std::fs::write(
            &path,
            "schema = 2\n\n[skills.baz]\nsource = \"authored\"\nname = \"qux\"\n",
        )
        .expect("write");
        let registry = Registry::load(&path).expect("load");
        assert_eq!(
            registry.resolve("qux", &[]).expect("logical").id.as_str(),
            "baz"
        );
    }
}
