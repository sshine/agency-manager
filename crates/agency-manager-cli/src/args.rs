//! Command-line arguments.

use std::path::PathBuf;

use agency_manager_core::Kind;
use clap::{Parser, Subcommand, ValueEnum};

#[derive(Debug, Parser)]
#[command(
    name = "agency-manager",
    version,
    about = "Manage agent skills, agents and OpenCode plugins",
    long_about = None,
)]
pub struct Args {
    /// Managed asset directory. Defaults to $AGENCY_MANAGER_ROOT, else
    /// ~/.config/agency-manager.
    #[arg(long, global = true, value_name = "DIR")]
    pub root: Option<PathBuf>,

    /// Skill linkfarm. Defaults to $AGENCY_MANAGER_DEST, else ~/.agents/skills.
    #[arg(long, global = true, value_name = "DIR")]
    pub dest: Option<PathBuf>,

    /// Agent linkfarm. Defaults to $AGENCY_MANAGER_AGENTS_DEST, else
    /// $XDG_CONFIG_HOME/opencode/agents.
    #[arg(long, global = true, value_name = "DIR")]
    pub agents_dest: Option<PathBuf>,

    /// Plugin linkfarm. Defaults to $AGENCY_MANAGER_PLUGINS_DEST, else
    /// $XDG_CONFIG_HOME/opencode/plugins.
    #[arg(long, global = true, value_name = "DIR")]
    pub plugins_dest: Option<PathBuf>,

    /// Origin cache. Defaults to $AGENCY_MANAGER_CACHE_DIR, else
    /// $XDG_CACHE_HOME/agency-manager/origins.
    #[arg(long, global = true, value_name = "DIR")]
    pub cache_dir: Option<PathBuf>,

    /// Wizard state directory. Defaults to $AGENCY_MANAGER_STATE_DIR, else
    /// $XDG_STATE_HOME/agency-manager.
    #[arg(long, global = true, value_name = "DIR")]
    pub state_dir: Option<PathBuf>,

    /// Never fetch; use only cached origins and vendored copies.
    #[arg(long, global = true)]
    pub offline: bool,

    /// Disable ANSI colour.
    #[arg(long, global = true)]
    pub no_color: bool,

    /// Print extra diagnostics.
    #[arg(short, long, global = true)]
    pub verbose: bool,

    #[command(subcommand)]
    pub command: Option<Command>,
}

/// A `--kind` value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum KindArg {
    Skill,
    Agent,
    Plugin,
}

impl From<KindArg> for Kind {
    fn from(value: KindArg) -> Self {
        match value {
            KindArg::Skill => Kind::Skill,
            KindArg::Agent => Kind::Agent,
            KindArg::Plugin => Kind::Plugin,
        }
    }
}

/// Convert repeatable `--kind` values into a kind filter.
pub fn kinds(values: &[KindArg]) -> Vec<Kind> {
    values.iter().copied().map(Kind::from).collect()
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Create the managed directory and an empty agency.toml.
    Init {
        /// Do not initialize a git repository in the managed directory.
        #[arg(long)]
        no_git: bool,
    },

    /// Vendor assets from a git repository.
    Add {
        /// Repository: owner/repo, an https/ssh URL, or a file:// URL.
        repo: String,

        /// Path inside the repository: a skill directory, an agent file, a
        /// plugin directory, or a directory containing several assets.
        #[arg(default_value = ".")]
        path: String,

        /// Restrict discovery to one or more kinds. Repeatable or comma-separated.
        #[arg(long, value_enum, value_delimiter = ',', action = clap::ArgAction::Append)]
        kind: Vec<KindArg>,

        /// Use this id for a single discovered asset.
        #[arg(long = "as", value_name = "ID")]
        as_id: Option<String>,

        /// Branch to track. Defaults to the remote HEAD.
        #[arg(long)]
        branch: Option<String>,

        /// Pin an exact revision instead of the branch head.
        #[arg(long)]
        rev: Option<String>,

        /// Symlink the added asset(s) into their linkfarms.
        #[arg(long, conflicts_with = "no_install")]
        link: bool,

        /// Do not fetch the origin first.
        #[arg(long)]
        no_fetch: bool,

        /// Do not symlink the added asset(s). This is the default.
        #[arg(long, hide = true)]
        no_install: bool,
    },

    /// Unregister assets, remove their links, and optionally delete files.
    #[command(alias = "rm")]
    Remove {
        /// Asset ids or names. At least one.
        #[arg(required = true)]
        names: Vec<String>,

        /// Restrict resolution to one or more kinds.
        #[arg(long, value_enum, value_delimiter = ',', action = clap::ArgAction::Append)]
        kind: Vec<KindArg>,

        /// Keep files even for vendored assets.
        #[arg(long, conflicts_with = "delete_files")]
        keep_files: bool,

        /// Delete files even for authored assets.
        #[arg(long)]
        delete_files: bool,

        /// Leave linkfarm entries alone.
        #[arg(long)]
        no_uninstall: bool,
    },

    /// Re-vendor assets at their pinned revisions.
    Sync {
        /// Asset ids or names. Omit for every vendored asset.
        names: Vec<String>,

        /// Restrict to one or more kinds.
        #[arg(long, value_enum, value_delimiter = ',', action = clap::ArgAction::Append)]
        kind: Vec<KindArg>,

        /// Report differences and exit non-zero instead of writing.
        #[arg(long)]
        check: bool,

        /// Do not relink after syncing.
        #[arg(long)]
        no_install: bool,
    },

    /// Move pins to the branch head and re-vendor.
    Update {
        /// Asset ids or names. Omit for every vendored asset.
        names: Vec<String>,

        /// Restrict to one or more kinds.
        #[arg(long, value_enum, value_delimiter = ',', action = clap::ArgAction::Append)]
        kind: Vec<KindArg>,

        /// Pin this exact revision. Requires exactly one name.
        #[arg(long, value_name = "REV")]
        to: Option<String>,

        /// Change the tracked branch.
        #[arg(long)]
        branch: Option<String>,

        /// Do not fetch origins first.
        #[arg(long)]
        no_fetch: bool,

        /// Show what would change without writing.
        #[arg(long)]
        dry_run: bool,

        /// Do not relink after updating.
        #[arg(long)]
        no_install: bool,
    },

    /// List registered and unregistered assets.
    #[command(alias = "ls")]
    List {
        /// Asset ids or names. Omit for everything.
        names: Vec<String>,

        /// Restrict to one or more kinds.
        #[arg(long, value_enum, value_delimiter = ',', action = clap::ArgAction::Append)]
        kind: Vec<KindArg>,

        /// Query upstream and show behind counts.
        #[arg(long)]
        check: bool,

        /// Show only assets that are behind; exits non-zero if any are.
        #[arg(long)]
        outdated: bool,

        /// Print machine-readable JSON.
        #[arg(long)]
        json: bool,
    },

    /// List assets with upstream behind counts.
    Status {
        /// Asset ids or names. Omit for everything.
        names: Vec<String>,

        /// Restrict to one or more kinds.
        #[arg(long, value_enum, value_delimiter = ',', action = clap::ArgAction::Append)]
        kind: Vec<KindArg>,

        /// Show only assets that are behind; exits non-zero if any are.
        #[arg(long)]
        outdated: bool,

        /// Print machine-readable JSON.
        #[arg(long)]
        json: bool,
    },

    /// Symlink registered assets into their linkfarms.
    Install {
        /// Asset ids or names. Omit for every registered asset.
        names: Vec<String>,

        /// Restrict to one or more kinds.
        #[arg(long, value_enum, value_delimiter = ',', action = clap::ArgAction::Append)]
        kind: Vec<KindArg>,

        /// Report what would happen without writing.
        #[arg(long)]
        dry_run: bool,

        /// Leave stale managed links in place.
        #[arg(long)]
        no_prune: bool,
    },

    /// Remove managed symlinks from the linkfarms.
    Uninstall {
        /// Asset ids or names.
        names: Vec<String>,

        /// Restrict to one or more kinds.
        #[arg(long, value_enum, value_delimiter = ',', action = clap::ArgAction::Append)]
        kind: Vec<KindArg>,

        /// Remove every managed link.
        #[arg(long)]
        all: bool,

        /// Report what would happen without writing.
        #[arg(long)]
        dry_run: bool,
    },

    /// View upstream repositories and unlink every asset from one.
    #[command(alias = "upstream")]
    Upstreams {
        #[command(subcommand)]
        command: Option<UpstreamsCommand>,

        /// Print machine-readable JSON.
        #[arg(long)]
        json: bool,
    },

    /// Scaffold an authored skill, agent or plugin.
    New {
        /// Asset id.
        id: String,

        /// Kind to create.
        #[arg(long, value_enum, default_value = "skill")]
        kind: KindArg,

        /// Initial description.
        #[arg(long)]
        description: Option<String>,

        /// Open the primary file in $EDITOR after creating it.
        #[arg(long)]
        edit: bool,

        /// Do not symlink the asset into its linkfarm.
        #[arg(long)]
        no_install: bool,
    },

    /// Register an existing asset below a kind directory.
    Register {
        /// Asset id.
        id: String,

        /// Kind of the asset. Omit to search all three.
        #[arg(long, value_enum)]
        kind: Option<KindArg>,

        /// Source directory name, e.g. authored or vendored.
        #[arg(long)]
        source: Option<String>,

        /// Do not symlink the asset into its linkfarm.
        #[arg(long)]
        no_install: bool,
    },

    /// Move an existing real asset into a kind's authored directory.
    Adopt {
        /// Asset id.
        id: String,

        /// Kind of the asset. Omit to detect it.
        #[arg(long, value_enum)]
        kind: Option<KindArg>,

        /// Source path. Defaults to the linkfarm entry for the id.
        #[arg(long, value_name = "PATH")]
        from: Option<PathBuf>,

        /// Do not symlink the asset after adopting it.
        #[arg(long)]
        no_install: bool,
    },

    /// Open an asset's primary file in $EDITOR.
    Edit {
        /// Asset id.
        id: String,

        /// Restrict resolution to one or more kinds.
        #[arg(long, value_enum, value_delimiter = ',', action = clap::ArgAction::Append)]
        kind: Vec<KindArg>,
    },

    /// Print a shell completion script.
    Completion {
        /// Shell to generate for.
        #[arg(value_enum)]
        shell: Shell,
    },

    /// Open the interactive dashboard.
    Tui,
}

#[derive(Debug, Subcommand)]
pub enum UpstreamsCommand {
    /// Remove the links of every asset vendored from a repository.
    Unlink {
        /// Repository as shown by `agency-manager upstreams`.
        repo: String,

        /// Report what would happen without writing.
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum Shell {
    Bash,
    Zsh,
    Fish,
}
