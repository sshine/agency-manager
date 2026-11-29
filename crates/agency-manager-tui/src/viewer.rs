//! The scrollable asset viewer opened with `Enter`.
//!
//! The viewer chooses the primary file for an asset, reads it, and keeps only
//! the scroll position. Rendering and wrapping live in [`crate::ui`], which
//! knows the terminal width.

use std::fs;
use std::path::{Path, PathBuf};

use agency_manager_core::Kind;
use agency_manager_core::status::AssetStatus;

use crate::app::{link_label, origin_label};

/// One open viewer, including its scroll position.
#[derive(Debug, Clone)]
pub struct Viewer {
    /// `kind/id`, shown in the modal border.
    pub title: String,
    /// Compact one-line facts: id/kind, origin, link, version, rev, behind.
    pub facts: String,
    /// The managed path, shown below the facts.
    pub managed_path: PathBuf,
    /// The file the content came from, if any.
    pub content_path: Option<PathBuf>,
    /// Logical content lines. Wrapping happens at draw time.
    pub content: Vec<String>,
    /// Why there is no content, or a note about the content.
    pub message: Option<String>,
    /// Top visual line, clamped by the last draw.
    pub scroll: usize,
    /// The largest useful scroll offset, updated by the last draw.
    pub max_scroll: usize,
    /// Visible content rows, updated by the last draw.
    pub viewport: usize,
}

impl Viewer {
    /// Build a viewer for one asset, reading its primary file.
    pub fn open(status: &AssetStatus) -> Self {
        let mut viewer = Self {
            title: status.label(),
            facts: facts(status),
            managed_path: status.managed_path.clone(),
            content_path: None,
            content: Vec::new(),
            message: None,
            scroll: 0,
            max_scroll: 0,
            viewport: 0,
        };

        if status.is_repo() {
            viewer.message = Some(repo_message(status));
            return viewer;
        }

        let path = primary_path(status);
        viewer.content_path = path.clone();
        match path {
            Some(path) if path.is_file() => match fs::read_to_string(&path) {
                Ok(content) => {
                    viewer.content = content.lines().map(str::to_string).collect();
                    if viewer.content.is_empty() {
                        viewer.message = Some(format!("{} is empty", path.display()));
                    }
                }
                Err(error) => {
                    viewer.message = Some(format!("Could not read {}: {error}", path.display()));
                }
            },
            Some(path) => {
                viewer.message = Some(missing_message(status, &path));
            }
            None => {
                viewer.message = Some(format!("{} has no primary file", status.label()));
            }
        }
        viewer
    }

    /// Scroll by whole lines, clamped to the last known content height.
    pub fn scroll_by(&mut self, delta: isize) {
        if delta < 0 {
            self.scroll = self.scroll.saturating_sub(delta.unsigned_abs());
        } else {
            self.scroll = self.scroll.saturating_add(delta as usize);
        }
        self.scroll = self.scroll.min(self.max_scroll);
    }

    /// Scroll by a viewport, deliberately larger than a line.
    pub fn page_by(&mut self, pages: isize) {
        let amount = self.viewport.max(1) as isize;
        self.scroll_by(pages.saturating_mul(amount));
    }

    pub fn to_top(&mut self) {
        self.scroll = 0;
    }

    /// Jump to the end. The next draw clamps this to the real content height.
    pub fn to_bottom(&mut self) {
        self.scroll = usize::MAX;
    }

    /// Record the wrapped content height and clamp the scroll position.
    pub fn update_layout(&mut self, content_height: usize, viewport: usize) {
        self.viewport = viewport;
        self.max_scroll = content_height.saturating_sub(viewport);
        self.scroll = self.scroll.min(self.max_scroll);
    }
}

/// The file `Enter` opens for an asset.
///
/// Skills read `SKILL.md`; agents are the Markdown file themselves; plugins
/// prefer `README.md` and fall back to `package.json`.
pub fn primary_path(status: &AssetStatus) -> Option<PathBuf> {
    match status.kind {
        Kind::Skill => Some(status.managed_path.join("SKILL.md")),
        Kind::Agent => Some(status.managed_path.clone()),
        Kind::Plugin => {
            let readme = status.managed_path.join("README.md");
            if readme.is_file() {
                Some(readme)
            } else {
                Some(status.managed_path.join("package.json"))
            }
        }
    }
}

fn facts(status: &AssetStatus) -> String {
    let mut parts = vec![
        status.label(),
        origin_label(status).to_string(),
        link_label(&status.link).to_string(),
    ];
    if let Some(version) = &status.version {
        parts.push(format!("v{version}"));
    }
    if let Some((_, _, _, rev)) = status.repo_field() {
        parts.push(format!("rev {}", short_rev(rev)));
    }
    if status.is_vendored() {
        parts.push(format!("behind {}", status.behind_label()));
    }
    parts.join(" · ")
}

fn short_rev(rev: &str) -> String {
    rev.chars().take(7).collect()
}

fn repo_message(status: &AssetStatus) -> String {
    let note = status
        .note
        .as_deref()
        .unwrap_or("repository has not been resolved");
    format!(
        "Repository declaration for {} — no asset file to show. {note}",
        status.source
    )
}

fn missing_message(status: &AssetStatus, path: &Path) -> String {
    match &status.note {
        Some(note) => format!("No file at {} — {note}", path.display()),
        None => format!("No file at {}", path.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agency_manager_core::install::LinkState;
    use agency_manager_core::registry::Origin;

    fn status(kind: Kind, managed_path: &Path) -> AssetStatus {
        AssetStatus {
            kind,
            id: "alpha".to_string(),
            name: None,
            source: "authored".to_string(),
            origin: Origin::Authored,
            registered: true,
            link: LinkState::Linked,
            managed_path: managed_path.to_path_buf(),
            description: None,
            version: None,
            upstream: None,
            note: None,
        }
    }

    #[test]
    fn a_skill_reads_skill_md() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("SKILL.md"), "# Alpha\n").expect("skill");
        let viewer = Viewer::open(&status(Kind::Skill, dir.path()));
        assert_eq!(
            viewer.content_path.as_deref(),
            Some(dir.path().join("SKILL.md").as_path())
        );
        assert_eq!(viewer.content, vec!["# Alpha"]);
        assert!(viewer.message.is_none());
    }

    #[test]
    fn an_agent_reads_its_markdown_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("alpha.md");
        std::fs::write(&path, "# Alpha agent\n").expect("agent");
        let viewer = Viewer::open(&status(Kind::Agent, &path));
        assert_eq!(viewer.content_path.as_deref(), Some(path.as_path()));
        assert_eq!(viewer.content, vec!["# Alpha agent"]);
    }

    #[test]
    fn a_plugin_prefers_readme_then_falls_back_to_package_json() {
        let dir = tempfile::tempdir().expect("tempdir");
        let package = dir.path().join("package.json");
        let readme = dir.path().join("README.md");
        std::fs::write(&package, "{\"name\":\"alpha\"}\n").expect("package");
        std::fs::write(&readme, "# Alpha plugin\n").expect("readme");

        let viewer = Viewer::open(&status(Kind::Plugin, dir.path()));
        assert_eq!(viewer.content_path.as_deref(), Some(readme.as_path()));
        assert_eq!(viewer.content, vec!["# Alpha plugin"]);

        std::fs::remove_file(&readme).expect("remove readme");
        let viewer = Viewer::open(&status(Kind::Plugin, dir.path()));
        assert_eq!(viewer.content_path.as_deref(), Some(package.as_path()));
        assert_eq!(viewer.content, vec!["{\"name\":\"alpha\"}"]);
    }

    #[test]
    fn a_missing_file_shows_a_message_instead_of_panicking() {
        let dir = tempfile::tempdir().expect("tempdir");
        let viewer = Viewer::open(&status(Kind::Skill, dir.path()));
        assert!(viewer.content.is_empty());
        assert!(
            viewer
                .message
                .as_deref()
                .is_some_and(|message| message.contains("No file at"))
        );
    }
}
