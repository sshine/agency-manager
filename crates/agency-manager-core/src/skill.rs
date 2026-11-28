//! Asset frontmatter parsing, name validation and scaffolding.

use std::path::Path;

use crate::error::{Error, Result};
use crate::kind::Kind;

/// The subset of an asset's frontmatter that agency-manager needs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AssetMeta {
    pub name: Option<String>,
    pub description: Option<String>,
    pub version: Option<String>,
}

/// Read metadata from a skill directory (`SKILL.md`), an agent file (the file
/// itself), or a plugin directory (`package.json`).
pub fn read_asset_meta(kind: Kind, path: &Path) -> Result<AssetMeta> {
    match kind {
        Kind::Skill => read_skill_meta(path),
        Kind::Agent => {
            let content = std::fs::read_to_string(path)
                .map_err(|_| Error::NotAnAsset(path.display().to_string()))?;
            parse_meta(&content)
        }
        Kind::Plugin => read_plugin_meta(path),
    }
}

/// Read and parse `SKILL.md` from a skill directory.
pub fn read_skill_meta(skill_dir: &Path) -> Result<AssetMeta> {
    let path = skill_dir.join("SKILL.md");
    let content = std::fs::read_to_string(&path)
        .map_err(|_| Error::NotAnAsset(skill_dir.display().to_string()))?;
    parse_meta(&content)
}

/// Read `SKILL.md` from a skill directory and require the file to exist.
pub fn read_skill_file(skill_dir: &Path) -> Result<String> {
    let path = skill_dir.join("SKILL.md");
    std::fs::read_to_string(&path).map_err(|_| Error::NotAnAsset(skill_dir.display().to_string()))
}

fn read_plugin_meta(plugin_dir: &Path) -> Result<AssetMeta> {
    let path = plugin_dir.join("package.json");
    let content = std::fs::read_to_string(&path)
        .map_err(|_| Error::NotAnAsset(plugin_dir.display().to_string()))?;
    let value: serde_json::Value =
        serde_json::from_str(&content).map_err(|e| Error::Yaml(e.to_string()))?;
    let string = |key: &str| {
        value
            .get(key)
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    Ok(AssetMeta {
        name: string("name"),
        description: string("description"),
        version: string("version"),
    })
}

/// Parse the YAML frontmatter at the top of a Markdown asset.
pub fn parse_meta(content: &str) -> Result<AssetMeta> {
    let content = content.strip_prefix('\u{feff}').unwrap_or(content);
    let mut lines = content.lines();
    if lines.next().map(str::trim) != Some("---") {
        return Ok(AssetMeta::default());
    }

    let mut yaml = String::new();
    let mut closed = false;
    for line in lines {
        if line.trim() == "---" {
            closed = true;
            break;
        }
        yaml.push_str(line);
        yaml.push('\n');
    }
    if !closed {
        return Err(Error::Yaml(
            "frontmatter is not closed with ---".to_string(),
        ));
    }

    let value: serde_yaml::Value =
        serde_yaml::from_str(&yaml).map_err(|e| Error::Yaml(e.to_string()))?;

    let name = string_field(&value, "name");
    let description = string_field(&value, "description");
    let version = value
        .get("metadata")
        .and_then(|m| m.get("version"))
        .and_then(|v| match v {
            serde_yaml::Value::String(s) => Some(s.clone()),
            serde_yaml::Value::Number(n) => Some(n.to_string()),
            _ => None,
        });

    Ok(AssetMeta {
        name,
        description,
        version,
    })
}

fn string_field(value: &serde_yaml::Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(serde_yaml::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Enforce the lowercase, hyphenated asset id convention.
pub fn validate_name(name: &str) -> Result<()> {
    if name.is_empty() || name.len() > 64 {
        return Err(Error::Invalid(format!("invalid asset id: {name}")));
    }
    if name.starts_with('-') || name.ends_with('-') {
        return Err(Error::Invalid(format!("invalid asset id: {name}")));
    }
    if !name
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err(Error::Invalid(format!(
            "asset id must be lowercase letters, digits and hyphens: {name}"
        )));
    }
    Ok(())
}

/// A minimal but valid `SKILL.md` scaffold.
pub fn scaffold_skill(name: &str, description: &str) -> String {
    let description = if description.trim().is_empty() {
        "TODO: describe what this skill does and when an agent should use it."
    } else {
        description.trim()
    };
    format!(
        "---\nname: {name}\ndescription: >-\n  {description}\n---\n\n# {name}\n\nTODO: write the skill instructions.\n"
    )
}

/// A minimal but valid agent scaffold.
pub fn scaffold_agent(name: &str, description: &str) -> String {
    let description = if description.trim().is_empty() {
        "TODO: describe when an agent should be used."
    } else {
        description.trim()
    };
    format!(
        "---\ndescription: >-\n  {description}\nmode: subagent\n---\n\n# {name}\n\nTODO: write the agent's instructions.\n"
    )
}

/// A minimal but valid `package.json` for an authored plugin.
pub fn scaffold_plugin_package(name: &str, description: &str) -> String {
    let description = if description.trim().is_empty() {
        "TODO: describe what this plugin does."
    } else {
        description.trim()
    };
    let value = serde_json::json!({
        "name": format!("opencode-{name}-plugin"),
        "version": "0.1.0",
        "description": description,
        "type": "module",
        "exports": { "./tui": "./tui.tsx" },
        "files": ["tui.tsx"],
        "peerDependencies": {
            "@opencode/plugin": ">=2.3.0",
            "@opentui/core": ">=0.8.4",
            "@opentui/solid": ">=0.8.4",
            "solid-js": ">=1.9.0"
        }
    });
    let mut text = serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".to_string());
    text.push('\n');
    text
}

/// A minimal TUI plugin entry point.
pub fn scaffold_plugin_entry(name: &str) -> String {
    format!(
        "import {{ Plugin }} from \"@opencode/plugin/tui\";\n\n/**\n * {name}.\n *\n * TODO: register TUI slots, commands or keybinds.\n */\nexport default Plugin.define({{\n  id: \"local.{name}\",\n  setup(_context) {{\n    return () => {{}};\n  }},\n}});\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_folded_description_and_version() {
        let meta = parse_meta(
            "---\nname: blog-post\ndescription: >-\n  Write a post.\nmetadata:\n  version: \"1.0\"\n---\n# Body\n",
        )
        .expect("meta");
        assert_eq!(meta.name.as_deref(), Some("blog-post"));
        assert_eq!(meta.description.as_deref(), Some("Write a post."));
        assert_eq!(meta.version.as_deref(), Some("1.0"));
    }

    #[test]
    fn missing_frontmatter_is_empty() {
        assert_eq!(
            parse_meta("# No frontmatter\n").expect("meta"),
            AssetMeta::default()
        );
    }

    #[test]
    fn validates_names() {
        validate_name("blog-post").expect("valid");
        assert!(validate_name("Blog_Post").is_err());
        assert!(validate_name("-blog").is_err());
    }

    #[test]
    fn scaffolds_are_valid_assets() {
        let skill = scaffold_skill("mine", "Mine.");
        assert_eq!(
            parse_meta(&skill).expect("skill").name.as_deref(),
            Some("mine")
        );

        let agent = scaffold_agent("think", "Think.");
        let meta = parse_meta(&agent).expect("agent");
        assert_eq!(meta.description.as_deref(), Some("Think."));
        assert!(agent.contains("mode: subagent"));

        let package = scaffold_plugin_package("turn-timer", "Timer.");
        let value: serde_json::Value = serde_json::from_str(&package).expect("json");
        assert_eq!(value["exports"]["./tui"], "./tui.tsx");
        assert!(scaffold_plugin_entry("turn-timer").contains("Plugin.define"));
    }
}
