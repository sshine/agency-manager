//! The three kinds of managed assets: skills, agents and OpenCode plugins.

use std::fmt;

use crate::error::{Error, Result};

/// A managed asset kind.
///
/// The kind determines the directory below the managed root, the registry
/// section, and the linkfarm where the asset is installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Skill,
    Agent,
    Plugin,
}

impl Kind {
    /// Every kind, in registry and display order.
    pub const ALL: [Kind; 3] = [Kind::Skill, Kind::Agent, Kind::Plugin];

    /// The singular name accepted by `--kind`.
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Skill => "skill",
            Kind::Agent => "agent",
            Kind::Plugin => "plugin",
        }
    }

    /// The registry section and directory name below the managed root.
    pub fn section(self) -> &'static str {
        match self {
            Kind::Skill => "skills",
            Kind::Agent => "agents",
            Kind::Plugin => "plugins",
        }
    }

    /// Parse a `--kind` value.
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "skill" | "skills" => Ok(Kind::Skill),
            "agent" | "agents" => Ok(Kind::Agent),
            "plugin" | "plugins" => Ok(Kind::Plugin),
            other => Err(Error::Invalid(format!(
                "unknown kind '{other}'; expected skill, agent or plugin"
            ))),
        }
    }

    /// Whether an asset of this kind is a single file rather than a directory.
    pub fn is_file(self) -> bool {
        matches!(self, Kind::Agent)
    }

    /// The basename this asset occupies in its linkfarm.
    pub fn link_name(self, id: &str) -> String {
        if self.is_file() {
            format!("{id}.md")
        } else {
            id.to_string()
        }
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for kind in Kind::ALL {
            assert_eq!(Kind::parse(kind.as_str()).expect("parse"), kind);
        }
        assert_eq!(Kind::parse("skills").expect("plural"), Kind::Skill);
        assert!(Kind::parse("other").is_err());
    }

    #[test]
    fn only_agents_are_files() {
        assert_eq!(Kind::Agent.link_name("think"), "think.md");
        assert_eq!(Kind::Skill.link_name("think"), "think");
        assert_eq!(Kind::Plugin.link_name("turn-timer"), "turn-timer");
    }
}
