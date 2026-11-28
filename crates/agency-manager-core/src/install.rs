//! Symlinking managed assets into their linkfarms.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::error::Result;
use crate::kind::Kind;
use crate::paths::Paths;
use crate::registry::{Entry, Registry};

/// What currently occupies a linkfarm entry for an asset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkState {
    Linked,
    Unlinked,
    Broken,
    ForeignDir,
    ForeignSymlink,
}

/// One conflict that prevented a link from being installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    pub kind: Kind,
    pub id: String,
    pub state: LinkState,
    pub detail: String,
}

/// The result of an install or uninstall pass.
#[derive(Debug, Clone, Default)]
pub struct InstallReport {
    pub linked: Vec<String>,
    pub already: Vec<String>,
    pub pruned: Vec<String>,
    pub removed: Vec<String>,
    pub conflicts: Vec<Conflict>,
}

impl InstallReport {
    pub fn is_ok(&self) -> bool {
        self.conflicts.is_empty()
    }
}

fn label(kind: Kind, id: &str) -> String {
    format!("{kind}/{id}")
}

/// Link every selected entry into its kind's linkfarm.
///
/// `kinds` scopes pruning when no entries are selected; an empty list means
/// every kind. Pruning is only ever performed for a full install.
pub fn install(
    paths: &Paths,
    registry: &Registry,
    entries: &[&Entry],
    dry_run: bool,
    prune: bool,
    kinds: &[Kind],
) -> Result<InstallReport> {
    let _ = registry;
    let scope: Vec<Kind> = if kinds.is_empty() {
        Kind::ALL.to_vec()
    } else {
        kinds.to_vec()
    };
    for kind in &scope {
        std::fs::create_dir_all(paths.dest_for(*kind))?;
    }

    let selected: Vec<&Entry> = entries
        .iter()
        .copied()
        .filter(|entry| !entry.is_repo())
        .collect();

    let mut desired: BTreeMap<Kind, BTreeSet<String>> = BTreeMap::new();
    for entry in &selected {
        desired
            .entry(entry.kind)
            .or_default()
            .insert(entry.id.clone());
    }

    let mut report = InstallReport::default();

    for entry in selected {
        let target = paths.asset_path(entry.kind, &entry.source, &entry.id);
        if !target_exists(entry.kind, &target) {
            report.conflicts.push(Conflict {
                kind: entry.kind,
                id: entry.id.clone(),
                state: LinkState::Unlinked,
                detail: format!("missing managed path: {}", target.display()),
            });
            continue;
        }

        let link = paths
            .dest_for(entry.kind)
            .join(entry.kind.link_name(&entry.id));
        match inspect(paths, entry.kind, &link, &target)? {
            LinkState::Linked => report.already.push(label(entry.kind, &entry.id)),
            LinkState::Unlinked => {
                if !dry_run {
                    create_link(&target, &link)?;
                }
                report.linked.push(label(entry.kind, &entry.id));
            }
            LinkState::Broken => {
                if !dry_run {
                    remove_link(&link)?;
                    create_link(&target, &link)?;
                }
                report.linked.push(label(entry.kind, &entry.id));
            }
            state @ (LinkState::ForeignDir | LinkState::ForeignSymlink) => {
                report.conflicts.push(Conflict {
                    kind: entry.kind,
                    id: entry.id.clone(),
                    state,
                    detail: format!(
                        "{} is not a link into {}; move it with `agency-manager adopt` or remove it",
                        link.display(),
                        paths.kind_dir(entry.kind).display()
                    ),
                });
            }
        }
    }

    // Pruning is only meaningful for a full install. A named install says
    // nothing about the links the caller did not ask to install, so it must
    // never remove them.
    if prune && entries.is_empty() {
        for kind in scope {
            for (link, id) in managed_links(paths, kind)? {
                if desired.get(&kind).is_some_and(|ids| ids.contains(&id)) {
                    continue;
                }
                // Prune only links whose asset is actually gone. A link whose
                // asset is merely unregistered still points at a real managed
                // path, so keep it: `register` can adopt it again.
                if link.exists() {
                    continue;
                }
                if !dry_run {
                    remove_link(&link)?;
                }
                report.pruned.push(label(kind, &id));
            }
        }
    }

    Ok(report)
}

/// Remove managed links, either by entry or every managed link in scope.
pub fn uninstall(
    paths: &Paths,
    entries: &[&Entry],
    all: bool,
    dry_run: bool,
    kinds: &[Kind],
) -> Result<InstallReport> {
    let scope: Vec<Kind> = if kinds.is_empty() {
        Kind::ALL.to_vec()
    } else {
        kinds.to_vec()
    };
    let mut report = InstallReport::default();

    if all {
        for kind in scope {
            for (link, id) in managed_links(paths, kind)? {
                if !dry_run {
                    remove_link(&link)?;
                }
                report.removed.push(label(kind, &id));
            }
        }
        return Ok(report);
    }

    for entry in entries {
        if entry.is_repo() {
            continue;
        }
        if !paths.dest_for(entry.kind).exists() {
            continue;
        }
        let target = paths.asset_path(entry.kind, &entry.source, &entry.id);
        let link = paths
            .dest_for(entry.kind)
            .join(entry.kind.link_name(&entry.id));
        match inspect(paths, entry.kind, &link, &target)? {
            LinkState::Linked | LinkState::Broken => {
                if !dry_run {
                    remove_link(&link)?;
                }
                report.removed.push(label(entry.kind, &entry.id));
            }
            LinkState::Unlinked => {}
            state @ (LinkState::ForeignDir | LinkState::ForeignSymlink) => {
                report.conflicts.push(Conflict {
                    kind: entry.kind,
                    id: entry.id.clone(),
                    state,
                    detail: format!("not a managed link: {}", link.display()),
                });
            }
        }
    }

    Ok(report)
}

/// Inspect what currently occupies a link path.
pub fn inspect(paths: &Paths, kind: Kind, link: &Path, target: &Path) -> Result<LinkState> {
    let metadata = match link.symlink_metadata() {
        Ok(metadata) => metadata,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(LinkState::Unlinked),
        Err(e) => return Err(e.into()),
    };

    if !metadata.file_type().is_symlink() {
        return Ok(LinkState::ForeignDir);
    }

    let current = std::fs::read_link(link)?;
    let resolved = if current.is_absolute() {
        current
    } else {
        link.parent().unwrap_or(Path::new(".")).join(current)
    };

    if same_path(&resolved, target) {
        return if target_exists(kind, target) {
            Ok(LinkState::Linked)
        } else {
            Ok(LinkState::Broken)
        };
    }

    if resolved.starts_with(paths.kind_dir(kind)) {
        Ok(LinkState::Broken)
    } else {
        Ok(LinkState::ForeignSymlink)
    }
}

fn target_exists(kind: Kind, target: &Path) -> bool {
    if kind.is_file() {
        target.is_file()
    } else {
        target.is_dir()
    }
}

fn same_path(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }
    match (left.canonicalize(), right.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

#[cfg(unix)]
fn create_link(target: &Path, link: &Path) -> Result<()> {
    if let Some(parent) = link.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::os::unix::fs::symlink(target, link)?;
    Ok(())
}

#[cfg(not(unix))]
fn create_link(_target: &Path, _link: &Path) -> Result<()> {
    Err(Error::Invalid(
        "symlink installation is only supported on Unix".to_string(),
    ))
}

fn remove_link(link: &Path) -> Result<()> {
    match std::fs::remove_file(link) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

/// Managed links in one linkfarm, paired with the asset id they install.
fn managed_links(paths: &Paths, kind: Kind) -> Result<Vec<(PathBuf, String)>> {
    let mut links = Vec::new();
    let dest = paths.dest_for(kind);
    if !dest.exists() {
        return Ok(links);
    }
    for entry in std::fs::read_dir(dest)? {
        let entry = entry?;
        let path = entry.path();
        let metadata = path.symlink_metadata()?;
        if !metadata.file_type().is_symlink() {
            continue;
        }
        let Ok(target) = std::fs::read_link(&path) else {
            continue;
        };
        let resolved = if target.is_absolute() {
            target
        } else {
            path.parent().unwrap_or(Path::new(".")).join(target)
        };
        if resolved.starts_with(paths.kind_dir(kind)) {
            let file_name = path
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let id = if kind.is_file() {
                file_name
                    .strip_suffix(".md")
                    .unwrap_or(&file_name)
                    .to_string()
            } else {
                file_name
            };
            links.push((path, id));
        }
    }
    links.sort();
    Ok(links)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(dir: &Path) -> Paths {
        Paths::resolve(
            Some(dir.join("root")),
            Some(dir.join("dest")),
            Some(dir.join("agents")),
            Some(dir.join("plugins")),
            Some(dir.join("cache")),
            Some(dir.join("state")),
        )
        .expect("paths")
    }

    #[test]
    fn a_non_symlink_is_a_foreign_directory() {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = paths(dir.path());
        std::fs::create_dir_all(paths.dest().join("foo")).expect("dest");
        let state = inspect(
            &paths,
            Kind::Skill,
            &paths.dest().join("foo"),
            &paths.asset_path(Kind::Skill, "authored", "foo"),
        )
        .expect("inspect");
        assert_eq!(state, LinkState::ForeignDir);
    }

    #[test]
    fn a_foreign_file_in_the_agent_linkfarm_is_never_replaced() {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = paths(dir.path());
        std::fs::create_dir_all(paths.dest_for(Kind::Agent)).expect("dest");
        std::fs::write(paths.dest_for(Kind::Agent).join("think.md"), "mine").expect("file");
        let state = inspect(
            &paths,
            Kind::Agent,
            &paths.dest_for(Kind::Agent).join("think.md"),
            &paths.asset_path(Kind::Agent, "authored", "think"),
        )
        .expect("inspect");
        assert_eq!(state, LinkState::ForeignDir);
    }
}
