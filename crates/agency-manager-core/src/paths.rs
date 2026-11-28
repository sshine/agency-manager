//! Resolved filesystem paths for an agency-manager installation.

use std::path::{Path, PathBuf};

use crate::error::{Error, Result};
use crate::kind::Kind;

/// The managed home, the three linkfarms, the disposable origin cache, and the
/// directory for wizard state.
#[derive(Debug, Clone)]
pub struct Paths {
    root: PathBuf,
    dest: PathBuf,
    agents_dest: PathBuf,
    plugins_dest: PathBuf,
    cache: PathBuf,
    state: PathBuf,
}

impl Paths {
    /// Resolve paths from optional CLI overrides, then environment variables,
    /// falling back to the defaults.
    ///
    /// `AGENCY_MANAGER_ROOT`, `_DEST`, `_AGENTS_DEST`, `_PLUGINS_DEST`,
    /// `_CACHE_DIR` and `_STATE_DIR` name each path independently. This makes
    /// the binary fully redirectable from the environment, which tests rely on,
    /// without having to fake `HOME`.
    #[allow(clippy::too_many_arguments)]
    pub fn resolve(
        root: Option<PathBuf>,
        dest: Option<PathBuf>,
        agents_dest: Option<PathBuf>,
        plugins_dest: Option<PathBuf>,
        cache: Option<PathBuf>,
        state: Option<PathBuf>,
    ) -> Result<Self> {
        let home = home_dir()?;

        let root = root
            .or_else(|| env_path("AGENCY_MANAGER_ROOT"))
            .unwrap_or_else(|| home.join(".config/agency-manager"));
        let dest = dest
            .or_else(|| env_path("AGENCY_MANAGER_DEST"))
            .unwrap_or_else(|| home.join(".agents/skills"));
        let config = env_path("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
        let agents_dest = agents_dest
            .or_else(|| env_path("AGENCY_MANAGER_AGENTS_DEST"))
            .unwrap_or_else(|| config.join("opencode/agents"));
        let plugins_dest = plugins_dest
            .or_else(|| env_path("AGENCY_MANAGER_PLUGINS_DEST"))
            .unwrap_or_else(|| config.join("opencode/plugins"));
        let cache = cache
            .or_else(|| env_path("AGENCY_MANAGER_CACHE_DIR"))
            .unwrap_or_else(|| {
                env_path("XDG_CACHE_HOME")
                    .unwrap_or_else(|| home.join(".cache"))
                    .join("agency-manager/origins")
            });
        let state = state
            .or_else(|| env_path("AGENCY_MANAGER_STATE_DIR"))
            .unwrap_or_else(|| {
                env_path("XDG_STATE_HOME")
                    .unwrap_or_else(|| home.join(".local/state"))
                    .join("agency-manager")
            });

        Ok(Self {
            root: absolute(root)?,
            dest: absolute(dest)?,
            agents_dest: absolute(agents_dest)?,
            plugins_dest: absolute(plugins_dest)?,
            cache: absolute(cache)?,
            state: absolute(state)?,
        })
    }

    /// The default managed directory, used by `init` when it prompts.
    pub fn default_root() -> Result<PathBuf> {
        Ok(home_dir()?.join(".config/agency-manager"))
    }

    /// The managed asset directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The active skills directory that agents read.
    pub fn dest(&self) -> &Path {
        &self.dest
    }

    /// The linkfarm for one kind.
    pub fn dest_for(&self, kind: Kind) -> &Path {
        match kind {
            Kind::Skill => &self.dest,
            Kind::Agent => &self.agents_dest,
            Kind::Plugin => &self.plugins_dest,
        }
    }

    /// The origin cache root.
    pub fn cache(&self) -> &Path {
        &self.cache
    }

    /// The directory containing wizard state.
    pub fn state_dir(&self) -> &Path {
        &self.state
    }

    /// `state.toml`, which remembers answers to optional setup questions.
    pub fn state(&self) -> PathBuf {
        self.state.join("state.toml")
    }

    /// `agency.toml` inside the managed home.
    pub fn registry(&self) -> PathBuf {
        self.root.join("agency.toml")
    }

    /// The directory for one kind, such as `skills/`.
    pub fn kind_dir(&self, kind: Kind) -> PathBuf {
        self.root.join(kind.section())
    }

    /// `skills/vendored/`, `agents/authored/`, and so on.
    pub fn source_dir(&self, kind: Kind, source: &str) -> PathBuf {
        self.kind_dir(kind).join(source)
    }

    /// The conventional vendored directory for a kind.
    pub fn vendored_dir(&self, kind: Kind) -> PathBuf {
        self.source_dir(kind, "vendored")
    }

    /// The conventional authored directory for a kind.
    pub fn authored_dir(&self, kind: Kind) -> PathBuf {
        self.source_dir(kind, "authored")
    }

    /// The path for one asset: a directory for skills and plugins, and a file
    /// named `<id>.md` for agents.
    pub fn asset_path(&self, kind: Kind, source: &str, id: &str) -> PathBuf {
        let base = self.source_dir(kind, source);
        if kind.is_file() {
            base.join(kind.link_name(id))
        } else {
            base.join(id)
        }
    }

    /// Create the managed home, both source directories for all three kinds,
    /// and the three linkfarms.
    pub fn ensure_layout(&self) -> Result<()> {
        for kind in Kind::ALL {
            std::fs::create_dir_all(self.authored_dir(kind))?;
            std::fs::create_dir_all(self.vendored_dir(kind))?;
            std::fs::create_dir_all(self.dest_for(kind))?;
        }
        Ok(())
    }
}

fn home_dir() -> Result<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or(Error::NoHome)
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn absolute(path: PathBuf) -> Result<PathBuf> {
    let expanded = expand_tilde(path)?;
    if expanded.is_absolute() {
        Ok(expanded)
    } else {
        Ok(std::env::current_dir()?.join(expanded))
    }
}

fn expand_tilde(path: PathBuf) -> Result<PathBuf> {
    let Some(text) = path.to_str() else {
        return Ok(path);
    };
    if text == "~" || text.starts_with("~/") {
        let home = home_dir()?;
        let rest = text.strip_prefix("~/").unwrap_or("");
        return Ok(home.join(rest));
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> Paths {
        Paths::resolve(
            Some(PathBuf::from("/tmp/agency-manager-root")),
            Some(PathBuf::from("/tmp/agency-manager-dest")),
            Some(PathBuf::from("/tmp/agency-manager-agents")),
            Some(PathBuf::from("/tmp/agency-manager-plugins")),
            Some(PathBuf::from("/tmp/agency-manager-cache")),
            Some(PathBuf::from("/tmp/agency-manager-state")),
        )
        .expect("paths")
    }

    #[test]
    fn layout_is_under_root() {
        let paths = paths();
        assert_eq!(
            paths.registry(),
            PathBuf::from("/tmp/agency-manager-root/agency.toml")
        );
        assert_eq!(
            paths.asset_path(Kind::Skill, "authored", "blog-post"),
            PathBuf::from("/tmp/agency-manager-root/skills/authored/blog-post")
        );
        assert_eq!(
            paths.asset_path(Kind::Agent, "vendored", "think"),
            PathBuf::from("/tmp/agency-manager-root/agents/vendored/think.md")
        );
        assert_eq!(
            paths.asset_path(Kind::Plugin, "authored", "turn-timer"),
            PathBuf::from("/tmp/agency-manager-root/plugins/authored/turn-timer")
        );
        assert_eq!(
            paths.state(),
            PathBuf::from("/tmp/agency-manager-state/state.toml")
        );
    }
}
