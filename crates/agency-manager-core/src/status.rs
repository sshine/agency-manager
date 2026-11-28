//! Inventory and upstream status for the CLI and TUI.

use std::path::PathBuf;

use crate::error::{Error, Result};
use crate::git::{Git, Upstream};
use crate::install::{LinkState, inspect};
use crate::kind::Kind;
use crate::paths::Paths;
use crate::registry::{Entry, Origin, Registry};
use crate::repo::Repo;
use crate::skill::read_asset_meta;

/// An asset as it exists locally, with optional upstream information.
#[derive(Debug, Clone)]
pub struct AssetStatus {
    pub kind: Kind,
    pub id: String,
    pub name: Option<String>,
    pub source: String,
    pub origin: Origin,
    pub registered: bool,
    pub link: LinkState,
    pub managed_path: PathBuf,
    pub description: Option<String>,
    pub version: Option<String>,
    pub upstream: Option<Upstream>,
    pub note: Option<String>,
}

impl AssetStatus {
    /// The logical upstream name.
    pub fn logical_name(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.id)
    }

    /// `kind/id`, as used by ambiguity errors and reports.
    pub fn label(&self) -> String {
        format!("{}/{}", self.kind, self.id)
    }

    pub fn is_vendored(&self) -> bool {
        self.origin.is_vendored()
    }

    pub fn is_repo(&self) -> bool {
        self.origin.is_repo()
    }

    pub fn is_outdated(&self) -> bool {
        match &self.upstream {
            Some(Upstream::Behind { repo, path }) => *repo > 0 || *path > 0,
            Some(Upstream::Diverged) | Some(Upstream::PathRemoved { .. }) => true,
            _ => false,
        }
    }

    pub fn behind_label(&self) -> String {
        match &self.upstream {
            Some(Upstream::Current) => "0/0".to_string(),
            Some(Upstream::Behind { repo, path }) => format!("{repo}/{path}"),
            Some(Upstream::Diverged) => "diverged".to_string(),
            Some(Upstream::PathRemoved { repo }) => format!("{repo}/gone"),
            Some(Upstream::Unreachable) => "unreachable".to_string(),
            Some(Upstream::Unknown(_)) => "?".to_string(),
            None => "-".to_string(),
        }
    }

    pub fn repo_field(&self) -> Option<(&str, &str, &str, &str)> {
        match &self.origin {
            Origin::Vendored {
                repo,
                path,
                branch,
                rev,
            } => Some((repo, path, branch, rev)),
            Origin::Repo { .. } | Origin::Authored => None,
        }
    }

    /// The repository and path for both resolved and unresolved entries.
    pub fn repo_target(&self) -> Option<(&str, &str)> {
        match &self.origin {
            Origin::Vendored { repo, path, .. } | Origin::Repo { repo, path, .. } => {
                Some((repo, path))
            }
            Origin::Authored => None,
        }
    }

    /// The non-error resolution status of an unresolved repository.
    pub fn repo_status(&self) -> Option<&str> {
        match &self.origin {
            Origin::Repo { status, .. } => status.as_deref(),
            _ => None,
        }
    }

    /// Why an unresolved repository failed.
    pub fn repo_error(&self) -> Option<&str> {
        match &self.origin {
            Origin::Repo { error, .. } => error.as_deref(),
            _ => None,
        }
    }
}

/// A locally discovered asset that may or may not be registered.
#[derive(Debug, Clone)]
pub struct Discovered {
    pub kind: Kind,
    pub source: String,
    pub id: String,
    pub path: PathBuf,
}

/// Build the local inventory, including unregistered and missing assets.
pub fn local(paths: &Paths, registry: &Registry) -> Result<Vec<AssetStatus>> {
    let mut statuses = Vec::new();

    for entry in registry.entries() {
        statuses.push(entry_status(paths, entry)?);
    }

    for found in scan_sources(paths)? {
        if let Some(entry) = registry.get(found.kind, &found.id)
            && entry.source == found.source
        {
            continue;
        }
        let meta = read_asset_meta(found.kind, &found.path).ok();
        let target = paths.asset_path(found.kind, &found.source, &found.id);
        let link = inspect(
            paths,
            found.kind,
            &paths
                .dest_for(found.kind)
                .join(found.kind.link_name(&found.id)),
            &target,
        )?;
        statuses.push(AssetStatus {
            kind: found.kind,
            id: found.id,
            name: None,
            source: found.source,
            origin: Origin::Authored,
            registered: false,
            link,
            managed_path: found.path,
            description: meta.as_ref().and_then(|m| m.description.clone()),
            version: meta.as_ref().and_then(|m| m.version.clone()),
            upstream: None,
            note: Some("unregistered".to_string()),
        });
    }

    statuses.sort_by(|a, b| {
        a.kind
            .cmp(&b.kind)
            .then(a.id.cmp(&b.id))
            .then(a.source.cmp(&b.source))
    });
    Ok(statuses)
}

fn entry_status(paths: &Paths, entry: &Entry) -> Result<AssetStatus> {
    let managed_path = paths.asset_path(entry.kind, &entry.source, &entry.id);
    let link = inspect(
        paths,
        entry.kind,
        &paths
            .dest_for(entry.kind)
            .join(entry.kind.link_name(&entry.id)),
        &managed_path,
    )?;
    let meta = read_asset_meta(entry.kind, &managed_path).ok();
    let matches_kind = if entry.kind.is_file() {
        managed_path.is_file()
    } else {
        managed_path.is_dir()
    };
    let note = if entry.is_repo() {
        Some(
            entry
                .repo_error()
                .or_else(|| entry.repo_status())
                .unwrap_or("repository has not been resolved")
                .to_string(),
        )
    } else if !matches_kind {
        Some("missing managed path".to_string())
    } else {
        None
    };

    Ok(AssetStatus {
        kind: entry.kind,
        id: entry.id.clone(),
        name: entry.name.clone(),
        source: entry.source.clone(),
        origin: entry.origin.clone(),
        registered: true,
        link,
        managed_path,
        description: meta.as_ref().and_then(|m| m.description.clone()),
        version: meta.as_ref().and_then(|m| m.version.clone()),
        upstream: None,
        note,
    })
}

/// Every asset directory or file below `<kind>/<source>/`.
///
/// Skills are directories containing `SKILL.md`; agents are `*.md` files;
/// plugins are directories containing `package.json`.
pub fn scan_sources(paths: &Paths) -> Result<Vec<Discovered>> {
    let mut found = Vec::new();

    for kind in Kind::ALL {
        let kind_dir = paths.kind_dir(kind);
        if !kind_dir.exists() {
            continue;
        }
        for source_entry in std::fs::read_dir(&kind_dir)? {
            let source_entry = source_entry?;
            if !source_entry.file_type()?.is_dir() {
                continue;
            }
            let source = source_entry.file_name().to_string_lossy().into_owned();
            for asset_entry in std::fs::read_dir(source_entry.path())? {
                let asset_entry = asset_entry?;
                let path = asset_entry.path();
                let file_type = asset_entry.file_type()?;
                let file_name = asset_entry.file_name().to_string_lossy().into_owned();

                let id = if kind.is_file() {
                    if !file_type.is_file() {
                        continue;
                    }
                    match file_name.strip_suffix(".md") {
                        Some(stem) if !stem.is_empty() => stem.to_string(),
                        _ => continue,
                    }
                } else {
                    if !file_type.is_dir() {
                        continue;
                    }
                    file_name
                };

                let valid = match kind {
                    Kind::Skill => path.join("SKILL.md").is_file(),
                    Kind::Agent => true,
                    Kind::Plugin => path.join("package.json").is_file(),
                };
                if !valid {
                    continue;
                }
                found.push(Discovered {
                    kind,
                    source: source.clone(),
                    id,
                    path,
                });
            }
        }
    }

    Ok(found)
}

/// Fill in upstream state for every vendored status.
pub fn check_upstream(git: &Git, statuses: &mut [AssetStatus]) {
    for status in statuses.iter_mut() {
        let Some((repo_text, path, branch, rev)) =
            status.repo_field().map(|(repo, path, branch, rev)| {
                (
                    repo.to_string(),
                    path.to_string(),
                    branch.to_string(),
                    rev.to_string(),
                )
            })
        else {
            continue;
        };
        let repo = match Repo::parse(&repo_text) {
            Ok(repo) => repo,
            Err(e) => {
                status.upstream = Some(Upstream::Unknown(e.to_string()));
                continue;
            }
        };
        status.upstream = Some(
            git.upstream(&repo, &rev, &branch, &path)
                .unwrap_or_else(|e| Upstream::Unknown(e.to_string())),
        );
    }
}

/// Resolve status queries with the same rules as the registry: exact id, then
/// a unique logical name, then an ambiguity listing `kind/id` candidates.
pub fn select(
    statuses: Vec<AssetStatus>,
    names: &[String],
    kinds: &[Kind],
) -> Result<Vec<AssetStatus>> {
    let in_kind = |status: &AssetStatus| kinds.is_empty() || kinds.contains(&status.kind);

    if names.is_empty() {
        return Ok(statuses
            .into_iter()
            .filter(|status| in_kind(status))
            .collect());
    }

    let mut selected = Vec::new();
    for name in names {
        let exact: Vec<&AssetStatus> = statuses
            .iter()
            .filter(|status| status.id == *name && in_kind(status))
            .collect();
        let found: Vec<AssetStatus> = match exact.len() {
            1 => vec![exact[0].clone()],
            0 => {
                let by_name: Vec<&AssetStatus> = statuses
                    .iter()
                    .filter(|status| status.logical_name() == name && in_kind(status))
                    .collect();
                match by_name.len() {
                    1 => vec![by_name[0].clone()],
                    0 => return Err(Error::NotFound(format!("asset '{name}'"))),
                    _ => return Err(ambiguous(name, &by_name)),
                }
            }
            _ => return Err(ambiguous(name, &exact)),
        };
        selected.extend(found);
    }
    Ok(selected)
}

fn ambiguous(query: &str, candidates: &[&AssetStatus]) -> Error {
    let mut labels: Vec<String> = candidates.iter().map(|status| status.label()).collect();
    labels.sort();
    Error::Conflict(format!(
        "'{query}' is ambiguous; candidates: {}; pass --kind",
        labels.join(", ")
    ))
}

/// Fail when a requested name is neither registered nor present on disk.
pub fn ensure_names_exist(paths: &Paths, registry: &Registry, names: &[String]) -> Result<()> {
    let statuses = local(paths, registry)?;
    for name in names {
        if !statuses
            .iter()
            .any(|status| status.id == *name || status.logical_name() == name)
        {
            return Err(Error::NotFound(format!("asset '{name}'")));
        }
    }
    Ok(())
}
