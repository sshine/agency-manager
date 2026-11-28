//! High-level operations shared by the CLI and TUI.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::{Error, Result};
use crate::git::{Git, Upstream};
use crate::install::{self, InstallReport, LinkState};
use crate::kind::Kind;
use crate::paths::Paths;
use crate::registry::{Entry, Origin, Registry};
use crate::repo::{Repo, normalize_skill_path};
use crate::skill::{
    parse_meta, read_asset_meta, scaffold_agent, scaffold_plugin_entry, scaffold_plugin_package,
    scaffold_skill, validate_name,
};
use crate::status::{self, AssetStatus};
use crate::vendor::{self, VendoredState};

/// Shared runtime context.
#[derive(Debug, Clone)]
pub struct Context {
    pub paths: Paths,
    pub offline: bool,
}

impl Context {
    pub fn new(paths: Paths, offline: bool) -> Self {
        Self { paths, offline }
    }

    pub fn git(&self) -> Git {
        Git::new(self.paths.cache().to_path_buf(), self.offline)
    }

    pub fn load(&self) -> Result<Registry> {
        Registry::load(&self.paths.registry())
    }

    /// Resolve paths the way `main` does, for tests and the TUI.
    pub fn from_paths(paths: Paths, offline: bool) -> Self {
        Self::new(paths, offline)
    }
}

#[derive(Debug, Clone)]
pub struct InitReport {
    pub registry_created: bool,
    pub git_initialized: bool,
}

/// Create the managed home, registry and (optionally) a git repository.
pub fn init(ctx: &Context, no_git: bool) -> Result<InitReport> {
    ctx.paths.ensure_layout()?;
    let registry_path = ctx.paths.registry();
    let registry_created = !registry_path.exists();
    if registry_created {
        Registry::empty(&registry_path).save()?;
    }

    let git_dir = ctx.paths.root().join(".git");
    let git_initialized = if !no_git && !git_dir.exists() {
        let status = Command::new("git")
            .args(["init", "--quiet"])
            .arg(ctx.paths.root())
            .status()
            .map_err(|e| Error::Git(format!("could not run git init: {e}")))?;
        if !status.success() {
            return Err(Error::Git("git init failed".to_string()));
        }
        true
    } else {
        false
    };

    Ok(InitReport {
        registry_created,
        git_initialized,
    })
}

/// The agency-manager repository and the skill it ships for agents.
pub const SELF_REPO: &str = "sshine/agency-manager";
pub const SELF_SKILL_PATH: &str = "skills/manage-skills";
pub const SELF_SKILL_NAME: &str = "manage-skills";

#[derive(Debug, Clone, Default)]
pub struct AddOptions {
    pub repo: String,
    pub path: String,
    /// Kinds to discover; empty means all three.
    pub kinds: Vec<Kind>,
    /// The id for a single discovered asset.
    pub as_id: Option<String>,
    pub branch: Option<String>,
    pub rev: Option<String>,
    pub no_fetch: bool,
    pub no_install: bool,
}

impl AddOptions {
    pub fn kinds_or_all(&self) -> Vec<Kind> {
        if self.kinds.is_empty() {
            Kind::ALL.to_vec()
        } else {
            self.kinds.clone()
        }
    }
}

/// The result of resolving a repository declaration into assets.
#[derive(Debug, Clone, Default)]
pub struct ResolveReport {
    pub repo: String,
    pub entries: Vec<Entry>,
    pub skipped: Vec<String>,
    pub note: Option<String>,
    pub error: Option<String>,
    pub install: Option<InstallReport>,
}

impl ResolveReport {
    /// A short, user-facing summary.
    pub fn summary(&self) -> String {
        if let Some(error) = &self.error {
            return format!(
                "could not resolve {}: {error}; kept as a faulty entry",
                self.repo
            );
        }
        if let Some(note) = &self.note {
            let mut text = format!("{}: {note}", self.repo);
            if !self.skipped.is_empty() {
                text.push_str(&format!(" ({})", self.skipped.join("; ")));
            }
            return text;
        }
        let labels: Vec<String> = self.entries.iter().map(|entry| entry.label()).collect();
        let mut text = if labels.is_empty() {
            format!("{}: no assets found", self.repo)
        } else {
            format!("added {} from {}", labels.join(", "), self.repo)
        };
        if !self.skipped.is_empty() {
            text.push_str(&format!(" (skipped {})", self.skipped.join("; ")));
        }
        text
    }
}

/// Declare a repository immediately, without touching the network.
///
/// Resolution into one or more assets happens separately in [`resolve_repo`]
/// so that callers can keep the UI responsive.
pub fn declare_repo(_ctx: &Context, opts: &AddOptions, registry: &mut Registry) -> Result<Entry> {
    let repo = Repo::parse(&opts.repo)?;
    let path = normalize_skill_path(&opts.path)?;
    let kind = opts.kinds.first().copied().unwrap_or(Kind::Skill);
    let repo_slug = sanitize_name(repo.repo_name());
    let requested = match &opts.as_id {
        Some(id) => {
            validate_name(id)?;
            id.clone()
        }
        None => repo_slug.clone(),
    };

    let existing = registry
        .entries()
        .find(|entry| {
            entry.is_repo()
                && entry.id == requested
                && entry.kind == kind
                && entry.repo() == Some(repo.original())
        })
        .cloned();
    if let Some(existing) = existing {
        let entry = Entry::repo_declaration(
            kind,
            requested.clone(),
            existing.source.clone(),
            repo.original(),
            path.clone(),
            opts.branch.clone(),
            opts.rev.clone(),
            None,
        );
        registry.insert(entry.clone())?;
        registry.save()?;
        return Ok(entry);
    }

    if opts.as_id.is_some() && registry.contains(kind, &requested) {
        return Err(Error::Conflict(format!(
            "{kind} '{requested}' is already declared in {}",
            registry.path().display()
        )));
    }

    let id = unique_id(registry, kind, &requested, None);
    let entry = Entry::repo_declaration(
        kind,
        id,
        "vendored",
        repo.original(),
        path,
        opts.branch.clone(),
        opts.rev.clone(),
        None,
    );
    registry.insert(entry.clone())?;
    registry.save()?;
    Ok(entry)
}

/// Resolve a declared repository into vendored assets.
///
/// Failures are recorded on the repository entry instead of removing it, so a
/// faulty declaration stays visible and retryable. This function performs the
/// fetch and may block on the network; callers should run it off the UI thread.
pub fn resolve_repo(
    ctx: &Context,
    registry: &mut Registry,
    id: &str,
    kinds: &[Kind],
    as_id: Option<&str>,
    fetch: bool,
    no_install: bool,
) -> ResolveReport {
    let repo_label = find_repo_declaration(registry, id)
        .and_then(|entry| entry.repo().map(str::to_string))
        .unwrap_or_else(|| id.to_string());

    let result = resolve_repo_inner(ctx, registry, id, kinds, as_id, fetch, no_install);
    match result {
        Ok(report) => report,
        Err(e) => {
            let message = e.to_string();
            if let Some(declaration) = find_repo_declaration(registry, id).cloned() {
                let _ = registry.set_repo_resolution(
                    declaration.kind,
                    id,
                    None,
                    None,
                    None,
                    Some(&message),
                );
                let _ = registry.save();
            }
            ResolveReport {
                repo: repo_label,
                error: Some(message),
                ..ResolveReport::default()
            }
        }
    }
}

fn find_repo_declaration<'a>(registry: &'a Registry, id: &str) -> Option<&'a Entry> {
    registry
        .entries()
        .find(|entry| entry.id == id && entry.is_repo())
}

fn resolve_repo_inner(
    ctx: &Context,
    registry: &mut Registry,
    id: &str,
    kinds: &[Kind],
    as_id: Option<&str>,
    fetch: bool,
    no_install: bool,
) -> Result<ResolveReport> {
    let declaration = find_repo_declaration(registry, id)
        .cloned()
        .ok_or_else(|| Error::NotFound(format!("repository '{id}'")))?;
    let Origin::Repo {
        repo: repo_text,
        path,
        branch: stored_branch,
        rev: stored_rev,
        ..
    } = declaration.origin.clone()
    else {
        unreachable!("find_repo_declaration only returns declarations");
    };

    let kinds = if kinds.is_empty() {
        Kind::ALL.to_vec()
    } else {
        kinds.to_vec()
    };

    let repo = Repo::parse(&repo_text)?;
    let git = ctx.git();
    git.ensure(&repo, fetch)?;

    let branch = match stored_branch.filter(|branch| !branch.is_empty()) {
        Some(branch) => branch,
        None => git.remote_head_branch_with(&repo, false)?,
    };
    crate::registry::validate_branch(&branch)?;

    let rev = match stored_rev.filter(|rev| !rev.is_empty()) {
        Some(rev) => git.resolve_rev_with(&repo, &rev, false)?,
        None => git.resolve_branch_with(&repo, &branch, false)?,
    };

    let found = discover(&git, &repo, &rev, &path, &kinds)?;
    let kind_list = kind_names(&kinds);
    if found.is_empty() {
        registry.set_repo_resolution(
            declaration.kind,
            id,
            Some(&branch),
            Some(&rev),
            Some(&format!("no {kind_list} found")),
            None,
        )?;
        registry.save()?;
        return Ok(ResolveReport {
            repo: repo.original().to_string(),
            note: Some(format!("no {kind_list} found")),
            ..ResolveReport::default()
        });
    }

    let single = found.len() == 1;
    if as_id.is_some() && !single {
        return Err(Error::Invalid(
            "--as requires the repository to resolve to exactly one asset".to_string(),
        ));
    }

    let repo_slug = sanitize_name(repo.repo_name());
    let mut entries = Vec::new();
    let mut skipped = Vec::new();

    for asset in &found {
        let logical = sanitize_name(&asset.logical);
        if logical.is_empty() {
            skipped.push(format!("{}: could not derive an id", asset.path));
            continue;
        }

        let requested = match as_id {
            Some(as_id) => as_id.to_string(),
            None => {
                let base = logical.clone();
                if id_available(
                    registry,
                    asset.kind,
                    &base,
                    Some((declaration.kind, &declaration.id)),
                ) {
                    base
                } else {
                    format!("{repo_slug}-{base}")
                }
            }
        };
        let target_id = unique_id(
            registry,
            asset.kind,
            &requested,
            Some((declaration.kind, &declaration.id)),
        );
        if let Some(as_id) = as_id
            && target_id != as_id
        {
            skipped.push(format!("{as_id}: already declared"));
            continue;
        }

        let dest = ctx.paths.asset_path(asset.kind, "vendored", &target_id);
        if dest.exists()
            && !registry.contains(asset.kind, &target_id)
            && !(asset.kind == declaration.kind && target_id == declaration.id)
        {
            skipped.push(format!(
                "{target_id}: {} already exists but is not registered",
                dest.display()
            ));
            continue;
        }

        vendor::vendor(&git, &repo, &rev, &asset.path, asset.kind, &dest)?;
        let entry = Entry::vendored(
            asset.kind,
            &target_id,
            "vendored",
            repo.original(),
            &asset.path,
            &branch,
            &rev,
        )
        .with_name((logical != target_id).then_some(logical));
        registry.insert(entry.clone())?;
        entries.push(entry);
    }

    if entries.is_empty() {
        let status = if skipped.is_empty() {
            "no assets added".to_string()
        } else {
            format!("no assets added: {}", skipped.join("; "))
        };
        registry.set_repo_resolution(
            declaration.kind,
            id,
            Some(&branch),
            Some(&rev),
            Some(&status),
            None,
        )?;
        registry.save()?;
        return Ok(ResolveReport {
            repo: repo.original().to_string(),
            skipped,
            note: Some("no assets added".to_string()),
            ..ResolveReport::default()
        });
    }

    if let Some(existing) = find_repo_declaration(registry, id) {
        registry.remove(existing.kind, id);
    }
    registry.save()?;

    let install = if no_install {
        None
    } else {
        let refs: Vec<&Entry> = entries.iter().collect();
        Some(install::install(
            &ctx.paths, registry, &refs, false, false, &kinds,
        )?)
    };

    Ok(ResolveReport {
        repo: repo.original().to_string(),
        entries,
        skipped,
        note: None,
        error: None,
        install,
    })
}

/// Declare and vendor assets from a repository.
pub fn add(ctx: &Context, opts: AddOptions, registry: &mut Registry) -> Result<ResolveReport> {
    let declared = declare_repo(ctx, &opts, registry)?;
    Ok(resolve_repo(
        ctx,
        registry,
        &declared.id,
        &opts.kinds_or_all(),
        opts.as_id.as_deref(),
        !opts.no_fetch,
        opts.no_install,
    ))
}

/// Vendor agency-manager's own `manage-skills` skill.
///
/// The first-run prompt is safe to repeat: an existing entry is reported
/// without touching the network or replacing the user's copy.
pub fn add_self_skill(ctx: &Context, registry: &mut Registry) -> Result<ResolveReport> {
    if registry.contains(Kind::Skill, SELF_SKILL_NAME) {
        return Ok(ResolveReport {
            repo: SELF_REPO.to_string(),
            note: Some(format!("{SELF_SKILL_NAME} is already registered")),
            ..ResolveReport::default()
        });
    }

    add(
        ctx,
        AddOptions {
            repo: SELF_REPO.to_string(),
            path: SELF_SKILL_PATH.to_string(),
            kinds: vec![Kind::Skill],
            as_id: Some(SELF_SKILL_NAME.to_string()),
            branch: None,
            rev: None,
            no_fetch: false,
            no_install: false,
        },
        registry,
    )
}

/// One asset found in an upstream repository.
#[derive(Debug, Clone)]
struct FoundAsset {
    kind: Kind,
    path: String,
    logical: String,
}

fn discover(
    git: &Git,
    repo: &Repo,
    rev: &str,
    path: &str,
    kinds: &[Kind],
) -> Result<Vec<FoundAsset>> {
    let mut found = Vec::new();

    if kinds.contains(&Kind::Skill) {
        for skill_path in skill_paths_for(git, repo, rev, path)? {
            let logical = match git.read_file(repo, rev, &skill_path).ok() {
                Some(content) => parse_meta(&content)
                    .ok()
                    .and_then(|meta| meta.name)
                    .unwrap_or_else(|| default_name(&skill_path, repo.repo_name())),
                None => default_name(&skill_path, repo.repo_name()),
            };
            found.push(FoundAsset {
                kind: Kind::Skill,
                path: skill_path,
                logical,
            });
        }
    }

    if kinds.contains(&Kind::Agent) {
        for agent_path in agent_paths(git, repo, rev, path)? {
            let logical = Path::new(&agent_path)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| default_name(&agent_path, repo.repo_name()));
            found.push(FoundAsset {
                kind: Kind::Agent,
                path: agent_path,
                logical,
            });
        }
    }

    if kinds.contains(&Kind::Plugin) {
        for plugin_path in plugin_paths(git, repo, rev, path)? {
            let logical = Path::new(&plugin_path)
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| default_name(&plugin_path, repo.repo_name()));
            found.push(FoundAsset {
                kind: Kind::Plugin,
                path: plugin_path,
                logical,
            });
        }
    }

    found.sort_by(|a, b| a.kind.cmp(&b.kind).then(a.path.cmp(&b.path)));
    Ok(found)
}

fn skill_paths_for(git: &Git, repo: &Repo, rev: &str, path: &str) -> Result<Vec<String>> {
    if path == "." {
        return git.skill_paths(repo, rev);
    }
    if git.skill_file_exists(repo, rev, path)? {
        return Ok(vec![path.to_string()]);
    }

    let all = git.skill_paths(repo, rev)?;
    let prefix = format!("{path}/");
    let _ = repo;
    let within: Vec<String> = all
        .into_iter()
        .filter(|candidate| candidate == path || candidate.starts_with(&prefix))
        .collect();
    Ok(within)
}

fn agent_paths(git: &Git, repo: &Repo, rev: &str, path: &str) -> Result<Vec<String>> {
    let all = git.list_files(repo, rev)?;
    if path != "." && path.ends_with(".md") {
        let _ = repo;
        if all.iter().any(|file| file == path) {
            return Ok(vec![path.to_string()]);
        }
        return Ok(Vec::new());
    }
    let base = if path == "." {
        "agents"
    } else {
        path.trim_end_matches('/')
    };
    if path != "." && base != "agents" && !base.starts_with("agents/") {
        return Ok(Vec::new());
    }
    let prefix = format!("{base}/");
    Ok(all
        .into_iter()
        .filter(|file| file.starts_with(&prefix) && file.ends_with(".md"))
        .collect())
}

fn plugin_paths(git: &Git, repo: &Repo, rev: &str, path: &str) -> Result<Vec<String>> {
    let all = git.list_files(repo, rev)?;
    let dirs: BTreeSet<String> = all
        .iter()
        .filter_map(|file| {
            let parent = file.strip_suffix("/package.json")?;
            Some(parent.to_string())
        })
        .collect();

    if path == "." {
        return Ok(dirs
            .into_iter()
            .filter(|dir| {
                dir.strip_prefix("plugins/")
                    .is_some_and(|rest| !rest.is_empty() && !rest.contains('/'))
            })
            .collect());
    }

    let trimmed = path.trim_end_matches('/');
    if dirs.contains(trimmed) {
        return Ok(vec![trimmed.to_string()]);
    }

    let prefix = format!("{trimmed}/");
    let within: Vec<String> = dirs
        .into_iter()
        .filter(|dir| {
            dir.strip_prefix(&prefix)
                .is_some_and(|rest| !rest.is_empty() && !rest.contains('/'))
        })
        .collect();
    let _ = repo;
    Ok(within)
}

fn kind_names(kinds: &[Kind]) -> String {
    kinds
        .iter()
        .map(|kind| format!("{kind}s"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn id_available(registry: &Registry, kind: Kind, id: &str, ignore: Option<(Kind, &str)>) -> bool {
    match ignore {
        Some((ignore_kind, ignore_id)) if ignore_kind == kind && ignore_id == id => true,
        _ => !registry.contains(kind, id),
    }
}

fn unique_id(
    registry: &Registry,
    kind: Kind,
    requested: &str,
    ignore: Option<(Kind, &str)>,
) -> String {
    if id_available(registry, kind, requested, ignore) {
        return requested.to_string();
    }
    for suffix in 2.. {
        let candidate = format!("{requested}-{suffix}");
        if id_available(registry, kind, &candidate, ignore) {
            return candidate;
        }
    }
    unreachable!("an unbounded suffix search always finds a free id")
}

/// Fold a repository or directory name into the asset id convention.
fn sanitize_name(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut last_dash = false;
    for ch in input.chars() {
        let ch = ch.to_ascii_lowercase();
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            out.push(ch);
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    out.trim_matches('-').to_string()
}

#[derive(Debug, Clone)]
pub struct SyncOutcome {
    pub kind: Kind,
    pub id: String,
    pub state: VendoredState,
}

/// Re-vendor selected assets at their pinned revisions.
pub fn sync(
    ctx: &Context,
    registry: &mut Registry,
    names: &[String],
    kinds: &[Kind],
    check: bool,
    no_install: bool,
) -> Result<Vec<SyncOutcome>> {
    let git = ctx.git();
    let selected: Vec<Entry> = select_vendored(registry, names, kinds)?
        .into_iter()
        .cloned()
        .collect();

    let mut outcomes = Vec::new();
    let mut changed = false;
    for entry in &selected {
        let (repo_text, path, _branch, rev) = vendored_parts(entry)?;
        let repo = Repo::parse(&repo_text)?;
        let rev = git.resolve_rev(&repo, &rev)?;

        if !git.path_exists(&repo, &rev, &path)? {
            return Err(Error::Git(format!(
                "{kind} path '{path}' does not exist at {rev} in {}",
                repo.original(),
                kind = entry.kind
            )));
        }

        let dest = ctx.paths.asset_path(entry.kind, &entry.source, &entry.id);
        let state = if check {
            vendor::check(&git, &repo, &rev, &path, entry.kind, &dest)?
        } else {
            vendor::vendor(&git, &repo, &rev, &path, entry.kind, &dest)?
        };

        if !check && state != VendoredState::Current {
            changed = true;
        }
        outcomes.push(SyncOutcome {
            kind: entry.kind,
            id: entry.id.clone(),
            state,
        });
    }

    if changed && !no_install && !check {
        let refs: Vec<&Entry> = selected.iter().collect();
        install::install(&ctx.paths, registry, &refs, false, false, kinds)?;
    }

    Ok(outcomes)
}

#[derive(Debug, Clone)]
pub struct UpdateOutcome {
    pub kind: Kind,
    pub id: String,
    pub old_rev: String,
    pub new_rev: String,
    pub state: VendoredState,
    pub upstream: Option<Upstream>,
    pub dry_run: bool,
}

#[derive(Debug, Clone)]
pub struct UpdateOptions<'a> {
    pub to: Option<&'a str>,
    pub branch: Option<&'a str>,
    pub no_fetch: bool,
    pub dry_run: bool,
    pub no_install: bool,
}

/// Move pins to the branch head (or a chosen revision) and re-vendor.
pub fn update(
    ctx: &Context,
    registry: &mut Registry,
    names: &[String],
    kinds: &[Kind],
    opts: UpdateOptions<'_>,
) -> Result<Vec<UpdateOutcome>> {
    let git = ctx.git();
    let selected: Vec<Entry> = select_vendored(registry, names, kinds)?
        .into_iter()
        .cloned()
        .collect();
    if opts.to.is_some() && selected.len() != 1 {
        return Err(Error::Invalid(
            "--to requires exactly one asset name".to_string(),
        ));
    }

    let mut outcomes = Vec::new();
    let mut changed = false;

    for entry in &selected {
        let (repo_text, path, old_branch, old_rev) = vendored_parts(entry)?;
        let repo = Repo::parse(&repo_text)?;
        let branch = opts.branch.unwrap_or(&old_branch).to_string();
        crate::registry::validate_branch(&branch)?;

        if !opts.no_fetch {
            git.ensure(&repo, true)?;
        }

        let new_rev = match opts.to {
            Some(rev) => git.resolve_rev_with(&repo, rev, false)?,
            None => git.resolve_branch_with(&repo, &branch, false)?,
        };

        if new_rev == old_rev && branch == old_branch {
            outcomes.push(UpdateOutcome {
                kind: entry.kind,
                id: entry.id.clone(),
                old_rev: old_rev.clone(),
                new_rev: new_rev.clone(),
                state: VendoredState::Current,
                upstream: None,
                dry_run: opts.dry_run,
            });
            continue;
        }

        if !git.path_exists(&repo, &new_rev, &path)? {
            return Err(Error::Git(format!(
                "{kind} path '{path}' does not exist at {new_rev} in {}; refusing to update",
                repo.original(),
                kind = entry.kind
            )));
        }

        let upstream = git
            .upstream_with(&repo, &old_rev, &branch, &path, false)
            .ok();

        if !opts.dry_run {
            let dest = ctx.paths.asset_path(entry.kind, &entry.source, &entry.id);
            let state = vendor::vendor(&git, &repo, &new_rev, &path, entry.kind, &dest)?;
            registry.set_rev(entry.kind, &entry.id, &new_rev)?;
            if branch != old_branch {
                registry.set_branch(entry.kind, &entry.id, &branch)?;
            }
            registry.save()?;
            changed = true;
            outcomes.push(UpdateOutcome {
                kind: entry.kind,
                id: entry.id.clone(),
                old_rev,
                new_rev,
                state,
                upstream,
                dry_run: opts.dry_run,
            });
        } else {
            outcomes.push(UpdateOutcome {
                kind: entry.kind,
                id: entry.id.clone(),
                old_rev,
                new_rev,
                state: VendoredState::Changed,
                upstream,
                dry_run: opts.dry_run,
            });
        }
    }

    if changed && !opts.no_install {
        let refs: Vec<&Entry> = selected.iter().collect();
        install::install(&ctx.paths, registry, &refs, false, false, kinds)?;
    }

    Ok(outcomes)
}

#[derive(Debug, Clone)]
pub struct RemoveOptions {
    pub keep_files: bool,
    pub delete_files: bool,
    pub no_uninstall: bool,
}

#[derive(Debug, Clone)]
pub struct RemoveOutcome {
    pub kind: Kind,
    pub id: String,
    pub files_deleted: bool,
}

/// Remove declarations, links, and (depending on origin) files.
pub fn remove(
    ctx: &Context,
    registry: &mut Registry,
    names: &[String],
    kinds: &[Kind],
    opts: RemoveOptions,
) -> Result<Vec<RemoveOutcome>> {
    if names.is_empty() {
        return Err(Error::Invalid(
            "remove requires at least one asset name".to_string(),
        ));
    }
    let selected: Vec<Entry> = registry
        .select(names, kinds)?
        .into_iter()
        .cloned()
        .collect();
    let mut outcomes = Vec::new();

    for entry in selected {
        let delete = if opts.keep_files {
            false
        } else if opts.delete_files {
            true
        } else {
            entry.origin.is_vendored()
        };

        if !opts.no_uninstall {
            let refs = [&entry];
            install::uninstall(&ctx.paths, &refs, false, false, kinds)?;
        }

        if delete {
            vendor::remove_asset(&ctx.paths.asset_path(entry.kind, &entry.source, &entry.id))?;
        }

        registry.remove(entry.kind, &entry.id);
        registry.save()?;
        outcomes.push(RemoveOutcome {
            kind: entry.kind,
            id: entry.id.clone(),
            files_deleted: delete,
        });
    }

    Ok(outcomes)
}

/// One asset behind an upstream repository, as shown in the upstream overview.
#[derive(Debug, Clone)]
pub struct UpstreamAsset {
    pub kind: Kind,
    pub id: String,
    pub path: String,
    pub link: LinkState,
    /// Whether this entry is a resolved asset. A repository declaration that
    /// has not resolved yet has no managed path and no link.
    pub is_asset: bool,
}

impl UpstreamAsset {
    pub fn label(&self) -> String {
        format!("{}/{}", self.kind, self.id)
    }
}

/// A group of assets that share one upstream repository.
#[derive(Debug, Clone)]
pub struct UpstreamGroup {
    pub repo: String,
    pub assets: Vec<UpstreamAsset>,
}

impl UpstreamGroup {
    /// The number of resolved assets from this upstream.
    pub fn asset_count(&self) -> usize {
        self.assets.iter().filter(|asset| asset.is_asset).count()
    }

    /// The number of resolved assets that are currently linked.
    pub fn linked_count(&self) -> usize {
        self.assets
            .iter()
            .filter(|asset| asset.is_asset && asset.link == LinkState::Linked)
            .count()
    }
}

/// Group every registered vendored asset by its upstream repository.
pub fn upstreams(ctx: &Context, registry: &Registry) -> Result<Vec<UpstreamGroup>> {
    let mut grouped: BTreeMap<String, Vec<UpstreamAsset>> = BTreeMap::new();

    for entry in registry.entries() {
        let Some(repo) = entry.repo() else {
            continue;
        };
        let path = entry.repo_path().unwrap_or(".").to_string();
        let link = if entry.is_repo() {
            LinkState::Unlinked
        } else {
            install::inspect(
                &ctx.paths,
                entry.kind,
                &ctx.paths
                    .dest_for(entry.kind)
                    .join(entry.kind.link_name(&entry.id)),
                &ctx.paths.asset_path(entry.kind, &entry.source, &entry.id),
            )?
        };
        grouped
            .entry(repo.to_string())
            .or_default()
            .push(UpstreamAsset {
                kind: entry.kind,
                id: entry.id.clone(),
                path,
                link,
                is_asset: !entry.is_repo(),
            });
    }

    Ok(grouped
        .into_iter()
        .map(|(repo, assets)| UpstreamGroup { repo, assets })
        .collect())
}

/// The result of unlinking every asset from one upstream.
#[derive(Debug, Clone)]
pub struct UnlinkUpstreamReport {
    pub request: String,
    /// The recorded upstream strings the request matched.
    pub matched: Vec<String>,
    /// The resolved asset labels the request selected.
    pub names: Vec<String>,
    pub install: InstallReport,
}

impl UnlinkUpstreamReport {
    pub fn is_ok(&self) -> bool {
        self.install.is_ok()
    }
}

/// Remove the linkfarm entries for every asset vendored from `repo`.
///
/// Files and registry entries are untouched, so `agency-manager install` can
/// link the assets again later.
pub fn unlink_upstream(
    ctx: &Context,
    registry: &Registry,
    repo: &str,
    dry_run: bool,
) -> Result<UnlinkUpstreamReport> {
    let requested = Repo::parse(repo)?;
    let mut matched = Vec::new();
    let mut entries = Vec::new();

    for entry in registry.entries() {
        let Some(recorded) = entry.repo() else {
            continue;
        };
        if !upstream_matches(recorded, repo, &requested) {
            continue;
        }
        matched.push(recorded.to_string());
        if !entry.is_repo() {
            entries.push(entry);
        }
    }

    matched.sort();
    matched.dedup();
    if matched.is_empty() {
        return Err(Error::NotFound(format!(
            "no upstream matching '{repo}'; run `agency-manager upstreams` to see them"
        )));
    }

    let names: Vec<String> = entries.iter().map(|entry| entry.label()).collect();
    let install = install::uninstall(&ctx.paths, &entries, false, dry_run, &[])?;

    Ok(UnlinkUpstreamReport {
        request: repo.to_string(),
        matched,
        names,
        install,
    })
}

fn upstream_matches(recorded: &str, requested_text: &str, requested: &Repo) -> bool {
    recorded == requested_text
        || Repo::parse(recorded).is_ok_and(|recorded| recorded.same_repository(requested))
}

/// Link selected (or all) registered assets into their linkfarms.
pub fn install_assets(
    ctx: &Context,
    registry: &Registry,
    names: &[String],
    kinds: &[Kind],
    dry_run: bool,
    prune: bool,
) -> Result<InstallReport> {
    let entries = registry.select(names, kinds)?;
    install::install(&ctx.paths, registry, &entries, dry_run, prune, kinds)
}

/// Remove links from the linkfarms without touching managed files.
pub fn uninstall_assets(
    ctx: &Context,
    registry: &Registry,
    names: &[String],
    kinds: &[Kind],
    all: bool,
    dry_run: bool,
) -> Result<InstallReport> {
    if !all && names.is_empty() {
        return Err(Error::Invalid(
            "uninstall requires asset names or --all".to_string(),
        ));
    }
    let entries = if all {
        Vec::new()
    } else {
        registry.select(names, kinds)?
    };
    install::uninstall(&ctx.paths, &entries, all, dry_run, kinds)
}

/// Scaffold an authored asset of the chosen kind.
pub fn new_asset(
    ctx: &Context,
    registry: &mut Registry,
    kind: Kind,
    id: &str,
    description: &str,
    no_install: bool,
) -> Result<Entry> {
    validate_name(id)?;
    if registry.contains(kind, id) {
        return Err(Error::Conflict(format!(
            "{kind} '{id}' is already declared"
        )));
    }
    let path = ctx.paths.asset_path(kind, "authored", id);
    if path.exists() {
        return Err(Error::Conflict(format!(
            "{} already exists; use `agency-manager register {id}`",
            path.display()
        )));
    }

    match kind {
        Kind::Skill => {
            std::fs::create_dir_all(&path)?;
            std::fs::write(path.join("SKILL.md"), scaffold_skill(id, description))?;
        }
        Kind::Agent => {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&path, scaffold_agent(id, description))?;
        }
        Kind::Plugin => {
            std::fs::create_dir_all(&path)?;
            std::fs::write(
                path.join("package.json"),
                scaffold_plugin_package(id, description),
            )?;
            std::fs::write(path.join("tui.tsx"), scaffold_plugin_entry(id))?;
        }
    }

    let entry = Entry::authored(kind, id, "authored");
    registry.insert(entry.clone())?;
    registry.save()?;

    if !no_install {
        let refs = [&entry];
        install::install(&ctx.paths, registry, &refs, false, false, &[kind])?;
    }
    Ok(entry)
}

/// Register an existing asset below a kind directory.
pub fn register(
    ctx: &Context,
    registry: &mut Registry,
    id: &str,
    kind: Option<Kind>,
    source: Option<&str>,
    no_install: bool,
) -> Result<Entry> {
    validate_name(id)?;

    let kinds: Vec<Kind> = kind
        .map(|kind| vec![kind])
        .unwrap_or_else(|| Kind::ALL.to_vec());
    if kinds.iter().any(|kind| registry.contains(*kind, id)) {
        return Err(Error::Conflict(format!(
            "'{id}' is already declared; use `agency-manager list`"
        )));
    }

    let candidates: Vec<(Kind, String, PathBuf)> = status::scan_sources(&ctx.paths)?
        .into_iter()
        .filter(|found| found.id == id && kinds.contains(&found.kind))
        .filter(|found| source.is_none_or(|source| found.source == source))
        .map(|found| (found.kind, found.source, found.path))
        .collect();

    let (found_kind, found_source, path) = match candidates.as_slice() {
        [] => {
            return Err(Error::NotFound(format!(
                "no asset named '{id}' below {}",
                ctx.paths.root().display()
            )));
        }
        [one] => (one.0, one.1.clone(), one.2.clone()),
        _ => {
            let labels: Vec<String> = candidates
                .iter()
                .map(|(kind, source, _)| format!("{kind}/{id} ({source})"))
                .collect();
            return Err(Error::Conflict(format!(
                "multiple assets named '{id}': {}; pass --kind or --source",
                labels.join(", ")
            )));
        }
    };

    if !valid_asset(found_kind, &path) {
        return Err(Error::NotAnAsset(path.display().to_string()));
    }

    let entry = Entry::authored(found_kind, id, found_source);
    registry.insert(entry.clone())?;
    registry.save()?;

    if !no_install {
        let refs = [&entry];
        install::install(&ctx.paths, registry, &refs, false, false, &[found_kind])?;
    }
    Ok(entry)
}

/// Move an existing real asset into `<kind>/authored/` and link it.
pub fn adopt(
    ctx: &Context,
    registry: &mut Registry,
    id: &str,
    kind: Option<Kind>,
    from: Option<&Path>,
    no_install: bool,
) -> Result<Entry> {
    validate_name(id)?;

    let (found_kind, source_path) = match (kind, from) {
        (Some(kind), Some(path)) => (kind, path.to_path_buf()),
        (Some(kind), None) => (kind, ctx.paths.dest_for(kind).join(kind.link_name(id))),
        (None, Some(path)) => (detect_kind(path)?, path.to_path_buf()),
        (None, None) => {
            let candidates: Vec<(Kind, PathBuf)> = Kind::ALL
                .iter()
                .map(|kind| (*kind, ctx.paths.dest_for(*kind).join(kind.link_name(id))))
                .filter(|(kind, path)| {
                    path.symlink_metadata()
                        .is_ok_and(|metadata| !metadata.file_type().is_symlink())
                        && valid_asset(*kind, path)
                })
                .collect();
            match candidates.as_slice() {
                [one] => (one.0, one.1.clone()),
                [] => {
                    return Err(Error::NotFound(format!(
                        "no real asset named '{id}' in a linkfarm; pass --from or --kind"
                    )));
                }
                _ => {
                    return Err(Error::Conflict(format!(
                        "multiple assets named '{id}' in the linkfarms; pass --kind"
                    )));
                }
            }
        }
    };

    if registry.contains(found_kind, id) {
        return Err(Error::Conflict(format!(
            "{found_kind} '{id}' is already declared"
        )));
    }

    let metadata = source_path
        .symlink_metadata()
        .map_err(|_| Error::NotFound(format!("{} does not exist", source_path.display())))?;
    if metadata.file_type().is_symlink() {
        return Err(Error::Conflict(format!(
            "{} is a symlink, not a real {}",
            source_path.display(),
            if found_kind.is_file() {
                "file"
            } else {
                "directory"
            }
        )));
    }
    if !valid_asset(found_kind, &source_path) {
        return Err(Error::NotAnAsset(source_path.display().to_string()));
    }

    let dest = ctx.paths.asset_path(found_kind, "authored", id);
    if dest.exists() {
        return Err(Error::Conflict(format!(
            "{} already exists",
            dest.display()
        )));
    }

    vendor::move_asset(&source_path, &dest)?;
    let entry = Entry::authored(found_kind, id, "authored");
    registry.insert(entry.clone())?;
    registry.save()?;

    if !no_install {
        let refs = [&entry];
        install::install(&ctx.paths, registry, &refs, false, false, &[found_kind])?;
    }
    Ok(entry)
}

fn detect_kind(path: &Path) -> Result<Kind> {
    if path.is_file() {
        return Ok(Kind::Agent);
    }
    if path.join("SKILL.md").is_file() {
        return Ok(Kind::Skill);
    }
    if path.join("package.json").is_file() {
        return Ok(Kind::Plugin);
    }
    Err(Error::NotAnAsset(path.display().to_string()))
}

fn valid_asset(kind: Kind, path: &Path) -> bool {
    match kind {
        Kind::Skill => path.join("SKILL.md").is_file(),
        Kind::Agent => path.is_file(),
        Kind::Plugin => path.join("package.json").is_file(),
    }
}

/// Open a file in the user's editor.
pub fn open_editor(path: &Path) -> Result<()> {
    let editor = std::env::var("VISUAL")
        .or_else(|_| std::env::var("EDITOR"))
        .unwrap_or_else(|_| "vi".to_string());
    let mut parts = editor.split_whitespace();
    let program = parts
        .next()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| Error::Invalid("empty editor command".to_string()))?;

    let status = Command::new(program)
        .args(parts)
        .arg(path)
        .status()
        .map_err(|e| {
            Error::Io(std::io::Error::new(
                e.kind(),
                format!("could not run {program}: {e}"),
            ))
        })?;
    if !status.success() {
        return Err(Error::Invalid(format!(
            "editor '{program}' exited with {status}"
        )));
    }
    Ok(())
}

/// The file `edit` opens for an asset: `SKILL.md`, the agent `.md`, or the
/// plugin's `tui.tsx` with `package.json` as the fallback.
pub fn asset_file(ctx: &Context, registry: &Registry, id: &str, kinds: &[Kind]) -> Result<PathBuf> {
    let entry = registry.resolve(id, kinds)?;
    let path = ctx.paths.asset_path(entry.kind, &entry.source, &entry.id);
    let file = match entry.kind {
        Kind::Skill => path.join("SKILL.md"),
        Kind::Agent => path.clone(),
        Kind::Plugin => {
            let tui = path.join("tui.tsx");
            if tui.is_file() {
                tui
            } else {
                path.join("package.json")
            }
        }
    };
    if !file.is_file() {
        return Err(Error::NotFound(format!("managed file {}", file.display())));
    }
    Ok(file)
}

/// List assets, optionally checking upstream state.
pub fn list(
    ctx: &Context,
    registry: &Registry,
    names: &[String],
    kinds: &[Kind],
    check: bool,
    outdated: bool,
) -> Result<Vec<AssetStatus>> {
    let mut statuses = status::local(&ctx.paths, registry)?;
    statuses = status::select(statuses, names, kinds)?;

    if check || outdated {
        status::check_upstream(&ctx.git(), &mut statuses);
    }
    if outdated {
        statuses.retain(|status| status.is_outdated());
    }
    Ok(statuses)
}

fn select_vendored<'a>(
    registry: &'a Registry,
    names: &[String],
    kinds: &[Kind],
) -> Result<Vec<&'a Entry>> {
    if names.is_empty() {
        return Ok(registry
            .entries()
            .filter(|entry| entry.origin.is_vendored())
            .filter(|entry| kinds.is_empty() || kinds.contains(&entry.kind))
            .collect());
    }
    names
        .iter()
        .map(|name| {
            let entry = registry.resolve(name, kinds)?;
            if entry.is_repo() {
                return Err(Error::Invalid(format!(
                    "'{name}' is an unresolved repository, not an asset"
                )));
            }
            if !entry.origin.is_vendored() {
                return Err(Error::Invalid(format!(
                    "{kind} '{name}' is authored and has no upstream",
                    kind = entry.kind
                )));
            }
            Ok(entry)
        })
        .collect()
}

fn vendored_parts(entry: &Entry) -> Result<(String, String, String, String)> {
    match &entry.origin {
        Origin::Vendored {
            repo,
            path,
            branch,
            rev,
        } => Ok((repo.clone(), path.clone(), branch.clone(), rev.clone())),
        Origin::Repo { .. } => Err(Error::Invalid(format!(
            "'{}' is an unresolved repository, not an asset",
            entry.id
        ))),
        Origin::Authored => Err(Error::Invalid(format!(
            "{kind} '{}' is authored and has no upstream",
            entry.id,
            kind = entry.kind
        ))),
    }
}

fn default_name(path: &str, repo_name: &str) -> String {
    if path == "." {
        return repo_name.to_string();
    }
    Path::new(path)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| repo_name.to_string())
}

/// Read an asset's metadata from the managed path, if present.
pub fn managed_meta(
    ctx: &Context,
    registry: &Registry,
    id: &str,
    kinds: &[Kind],
) -> Option<crate::skill::AssetMeta> {
    let entry = registry.resolve(id, kinds).ok()?;
    read_asset_meta(
        entry.kind,
        &ctx.paths.asset_path(entry.kind, &entry.source, &entry.id),
    )
    .ok()
}

/// The `kind/id` labels of every vendored entry, used by reports.
pub fn vendored_labels(registry: &Registry) -> Vec<String> {
    registry
        .entries()
        .filter(|entry| entry.origin.is_vendored())
        .map(Entry::label)
        .collect()
}
