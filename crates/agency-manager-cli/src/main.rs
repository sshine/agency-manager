//! # agency-manager
//!
//! Manage agent skills, agents and OpenCode plugins as a mixture of vendored
//! upstream copies and assets authored in the managed directory.
//!
//! `agency-manager` keeps a managed home at `~/.config/agency-manager/` with an
//! `agency.toml` registry and one directory per kind:
//!
//! ```text
//! skills/<source>/<id>/       SKILL.md and sibling files
//! agents/<source>/<id>.md     one Markdown agent per file
//! plugins/<source>/<id>/      a TUI plugin with its own package.json
//! ```
//!
//! `vendored` and `authored` are conventions for `<source>`, not hardcoded
//! behaviour. Assets are symlinked into three linkfarms:
//!
//! ```text
//! skills  -> ~/.agents/skills/<id>
//! agents  -> $XDG_CONFIG_HOME/opencode/agents/<id>.md
//! plugins -> $XDG_CONFIG_HOME/opencode/plugins/<id>
//! ```
//!
//! Vendored assets can be synced at their pinned revision or updated to the
//! upstream branch head, with a heuristic that reports both how many commits
//! the repository is ahead and how many of those touch the asset's path.
//!
//! ## Usage
//!
//! ```text
//! $ agency-manager --help
//! Manage agent skills, agents and OpenCode plugins
//!
//! Commands:
//!   init        Create the managed directory and an empty agency.toml
//!   add         Vendor assets from a git repository
//!   remove      Unregister assets, remove their links, and optionally delete files
//!   sync        Re-vendor assets at their pinned revisions
//!   update      Move pins to the branch head and re-vendor
//!   list        List registered and unregistered assets
//!   status      List assets with upstream behind counts
//!   install     Symlink registered assets into their linkfarms
//!   uninstall   Remove managed symlinks from the linkfarms
//!   upstreams   View upstream repositories and unlink every asset from one
//!   new         Scaffold an authored skill, agent or plugin
//!   register    Register an existing asset below a kind directory
//!   adopt       Move an existing real asset into a kind's authored directory
//!   edit        Open an asset's primary file in $EDITOR
//!   completion  Print a shell completion script
//!   tui         Open the interactive dashboard
//! ```
//!
//! Run without a command in a terminal to open the dashboard. The TUI uses the
//! same operations as the subcommands and keeps every shortcut visible in its
//! keybar. Adding a repository vendors it without linking by default; pass
//! `--link`, or turn on the link toggle in the add form, to symlink the new
//! assets right away. The `upstreams` command and the dashboard's upstream
//! overview group assets by their source repository, across all three kinds,
//! and can unlink every asset from one in a single step.
//!
//! `--kind skill|agent|plugin` restricts discovery, resolution and operations.
//! It is repeatable and comma-separated. Without it, every kind participates.
//! Cross-kind duplicates such as a skill and an agent both named `foo` keep
//! plain ids because they live in different linkfarms. Same-kind duplicates
//! get a prefixed id: `<repo-basename>-<name>` for vendored assets and
//! `<source>-<name>` otherwise. Use `--as <id>` to choose the id of a single
//! `add`ed asset.
//!
//! ## Registry
//!
//! ```toml
//! schema = 2
//!
//! [skills.agentic-playwright-nix]
//! source = "vendored"
//! repo = "sshine/skills"
//! path = "agentic-playwright-nix"
//! branch = "main"
//! rev = "84a1a07..."
//!
//! [skills.blog-post]
//! source = "authored"
//!
//! [agents.think]
//! source = "authored"
//!
//! [plugins.turn-timer]
//! source = "authored"
//! ```
//!
//! The section key is the id. `source` names the directory below the kind. An
//! entry with `repo`, `path`, `branch` and `rev` is vendored; an entry with only
//! `source` is authored. When the id was disambiguated, `name` stores the
//! original logical name:
//!
//! ```toml
//! [plugins.mped-skills-justfile-hygiene]
//! source = "vendored"
//! name = "justfile-hygiene"
//! repo = "eisbaw/mped-skills"
//! path = "skills/justfile-hygiene"
//! branch = "main"
//! rev = "7338808..."
//! ```
//!
//! A repository that contains assets is discovered in every selected kind:
//! skills are directories with `SKILL.md`, agents are `*.md` files below
//! `agents/`, and plugins are immediate subdirectories of `plugins/` with a
//! `package.json`. An entry with `repo` and `path` but no complete pin is a
//! repository declaration. It may be unreachable or contain nothing; it stays
//! in the registry as a faulty entry that a later retry can resolve.
//!
//! ## Origin cache
//!
//! Upstream repositories are bare mirrors under
//! `$XDG_CACHE_HOME/agency-manager/origins/`, named by transport, host,
//! transport user, namespace and repository:
//!
//! ```text
//! git+https/github.com/anonymous/sshine/skills.git
//! git+ssh/github.com/git/sshine/skills.git
//! ```
//!
//! The cache is disposable. Vendored copies live in the managed directory and
//! are the source of truth; deleting the cache never removes an installed
//! asset.
//!
//! ## Installation
//!
//! ```text
//! nix run github:sshine/agency-manager
//! nix profile install github:sshine/agency-manager
//! cargo install --path crates/agency-manager-cli
//! ```
//!
//! The repository README covers NixOS and Nix system-manager installation, with
//! an overlay and a flake example that uses the prebuilt
//! `agency-manager-bin` package.
//!
//! Every default path can also be redirected from the environment:
//! `AGENCY_MANAGER_ROOT`, `AGENCY_MANAGER_DEST`, `AGENCY_MANAGER_AGENTS_DEST`,
//! `AGENCY_MANAGER_PLUGINS_DEST`, `AGENCY_MANAGER_CACHE_DIR` and
//! `AGENCY_MANAGER_STATE_DIR`. The matching command-line flags win over the
//! environment. This keeps a test or a throwaway run away from the real
//! `~/.agents/` and `~/.config/opencode/` directories.
//!
//! `git` must be on `PATH`; the Nix package wraps the binary with it.

mod args;
mod color;
mod output;

use std::io::{IsTerminal, Write};
use std::process::ExitCode;

use clap::{CommandFactory, Parser};

use agency_manager_core::git::Upstream;
use agency_manager_core::kind::Kind;
use agency_manager_core::ops::{self, AddOptions, Context, RemoveOptions};
use agency_manager_core::vendor::VendoredState;
use agency_manager_core::{Error, Paths, Result};

use args::{Args, Command as CliCommand, Shell, UpstreamsCommand, kinds};
use color::Color;

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<ExitCode> {
    let mut args = Args::parse();

    // `init` asks for the managed directory when it can talk to a terminal.
    // Non-TTY runs, and runs with --root or AGENCY_MANAGER_ROOT, use the
    // resolved default without prompting.
    if matches!(args.command, Some(CliCommand::Init { .. }))
        && args.root.is_none()
        && std::io::stdin().is_terminal()
        && std::io::stdout().is_terminal()
    {
        args.root = Some(prompt_root()?);
    }

    let paths = Paths::resolve(
        args.root,
        args.dest,
        args.agents_dest,
        args.plugins_dest,
        args.cache_dir,
        args.state_dir,
    )?;
    let ctx = Context::new(paths, args.offline);
    let color = Color::new(args.no_color);

    match args.command {
        None => {
            if std::io::stdout().is_terminal() {
                agency_manager_tui::run(ctx)?;
                Ok(ExitCode::SUCCESS)
            } else {
                Args::command().print_help().map_err(Error::Io)?;
                println!();
                Ok(ExitCode::SUCCESS)
            }
        }
        Some(command) => dispatch(&ctx, &color, args.verbose, command),
    }
}

fn prompt_root() -> Result<std::path::PathBuf> {
    let default = std::env::var_os("AGENCY_MANAGER_ROOT")
        .filter(|value| !value.is_empty())
        .map(std::path::PathBuf::from)
        .map(Ok)
        .unwrap_or_else(Paths::default_root)?;
    print!("Managed directory [{}]: ", default.display());
    std::io::stdout().flush().map_err(Error::Io)?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).map_err(Error::Io)?;
    let answer = line.trim();
    if answer.is_empty() {
        Ok(default)
    } else {
        Ok(std::path::PathBuf::from(answer))
    }
}

fn dispatch(ctx: &Context, color: &Color, verbose: bool, command: CliCommand) -> Result<ExitCode> {
    match command {
        CliCommand::Init { no_git } => {
            let report = ops::init(ctx, no_git)?;
            println!("managed directory: {}", ctx.paths.root().display());
            if report.registry_created {
                println!("  created {}", ctx.paths.registry().display());
            } else {
                println!("  kept {}", ctx.paths.registry().display());
            }
            if report.git_initialized {
                println!("  initialized git repository");
            }
            Ok(ExitCode::SUCCESS)
        }

        CliCommand::Add {
            repo,
            path,
            kind,
            as_id,
            branch,
            rev,
            link,
            no_fetch,
            ..
        } => {
            let mut registry = ctx.load()?;
            let report = ops::add(
                ctx,
                AddOptions {
                    repo,
                    path,
                    kinds: kinds(&kind),
                    as_id,
                    branch,
                    rev,
                    no_fetch,
                    no_install: !link,
                },
                &mut registry,
            )?;
            print_add(&report, color);
            if report.error.is_some() {
                return Ok(ExitCode::from(1));
            }
            if let Some(report) = &report.install {
                output::print_install_report(report, color);
                if !report.is_ok() {
                    return Ok(ExitCode::from(1));
                }
            }
            Ok(ExitCode::SUCCESS)
        }

        CliCommand::Remove {
            names,
            kind,
            keep_files,
            delete_files,
            no_uninstall,
        } => {
            let mut registry = ctx.load()?;
            let outcomes = ops::remove(
                ctx,
                &mut registry,
                &names,
                &kinds(&kind),
                RemoveOptions {
                    keep_files,
                    delete_files,
                    no_uninstall,
                },
            )?;
            for outcome in outcomes {
                if outcome.files_deleted {
                    println!(
                        "  {} {}/{} (files deleted)",
                        color.red("removed"),
                        outcome.kind,
                        outcome.id
                    );
                } else {
                    println!(
                        "  {} {}/{} (files kept)",
                        color.yellow("removed"),
                        outcome.kind,
                        outcome.id
                    );
                }
            }
            Ok(ExitCode::SUCCESS)
        }

        CliCommand::Sync {
            names,
            kind,
            check,
            no_install,
        } => {
            let mut registry = ctx.load()?;
            let outcomes = ops::sync(ctx, &mut registry, &names, &kinds(&kind), check, no_install)?;
            let mut out_of_sync = false;
            for outcome in &outcomes {
                let label = format!("{}/{}", outcome.kind, outcome.id);
                match outcome.state {
                    VendoredState::Current => {
                        if verbose {
                            println!("  {} {label}", color.dim("ok"));
                        }
                    }
                    VendoredState::Changed => {
                        out_of_sync = true;
                        if check {
                            eprintln!("  {} {label}", color.red("changed"));
                        } else {
                            println!("  {} {label}", color.yellow("updated"));
                        }
                    }
                    VendoredState::Missing => {
                        out_of_sync = true;
                        if check {
                            eprintln!("  {} {label}", color.red("missing"));
                        } else {
                            println!("  {} {label}", color.green("vendored"));
                        }
                    }
                }
            }
            if check {
                if out_of_sync {
                    Ok(ExitCode::from(1))
                } else {
                    println!("{} asset(s) in sync", outcomes.len());
                    Ok(ExitCode::SUCCESS)
                }
            } else if !out_of_sync {
                println!("{} asset(s) already in sync", outcomes.len());
                Ok(ExitCode::SUCCESS)
            } else {
                println!(
                    "synced {} of {} asset(s)",
                    outcomes
                        .iter()
                        .filter(|o| o.state != VendoredState::Current)
                        .count(),
                    outcomes.len()
                );
                Ok(ExitCode::SUCCESS)
            }
        }

        CliCommand::Update {
            names,
            kind,
            to,
            branch,
            no_fetch,
            dry_run,
            no_install,
        } => {
            let mut registry = ctx.load()?;
            let outcomes = ops::update(
                ctx,
                &mut registry,
                &names,
                &kinds(&kind),
                ops::UpdateOptions {
                    to: to.as_deref(),
                    branch: branch.as_deref(),
                    no_fetch,
                    dry_run,
                    no_install,
                },
            )?;
            for outcome in &outcomes {
                let label = format!("{}/{}", outcome.kind, outcome.id);
                if outcome.state == VendoredState::Current && outcome.old_rev == outcome.new_rev {
                    println!("  {} {label} (already current)", color.dim("ok"));
                    continue;
                }
                let verb = if outcome.dry_run {
                    color.yellow("would update")
                } else {
                    color.green("updated")
                };
                let behind = match &outcome.upstream {
                    Some(Upstream::Behind { repo, path }) => format!(" [{repo}/{path} behind]"),
                    Some(Upstream::Diverged) => " [diverged]".to_string(),
                    Some(Upstream::PathRemoved { .. }) => " [path removed]".to_string(),
                    _ => String::new(),
                };
                println!(
                    "  {verb} {label} {} -> {}{behind}",
                    short(&outcome.old_rev),
                    short(&outcome.new_rev)
                );
            }
            Ok(ExitCode::SUCCESS)
        }

        CliCommand::List {
            names,
            kind,
            check,
            outdated,
            json,
        } => list_command(ctx, color, &names, &kinds(&kind), check, outdated, json),

        CliCommand::Status {
            names,
            kind,
            outdated,
            json,
        } => list_command(ctx, color, &names, &kinds(&kind), true, outdated, json),

        CliCommand::Install {
            names,
            kind,
            dry_run,
            no_prune,
        } => {
            let registry = ctx.load()?;
            let report =
                ops::install_assets(ctx, &registry, &names, &kinds(&kind), dry_run, !no_prune)?;
            output::print_install_report(&report, color);
            Ok(exit_for_report(&report))
        }

        CliCommand::Uninstall {
            names,
            kind,
            all,
            dry_run,
        } => {
            let registry = ctx.load()?;
            let report =
                ops::uninstall_assets(ctx, &registry, &names, &kinds(&kind), all, dry_run)?;
            output::print_install_report(&report, color);
            Ok(exit_for_report(&report))
        }

        CliCommand::Upstreams { command, json } => upstreams_command(ctx, color, command, json),

        CliCommand::New {
            id,
            kind,
            description,
            edit,
            no_install,
        } => {
            let kind = Kind::from(kind);
            let mut registry = ctx.load()?;
            let entry = ops::new_asset(
                ctx,
                &mut registry,
                kind,
                &id,
                description.as_deref().unwrap_or(""),
                no_install,
            )?;
            println!("  {} authored {kind} {}", color.green("created"), entry.id);
            let path = ctx.paths.asset_path(entry.kind, &entry.source, &entry.id);
            println!(
                "  edit {} to write it",
                if entry.kind == Kind::Agent {
                    path.display().to_string()
                } else {
                    path.join(primary_file(entry.kind)).display().to_string()
                }
            );
            if edit {
                let file = ops::asset_file(ctx, &registry, &entry.id, &[entry.kind])?;
                ops::open_editor(&file)?;
            }
            Ok(ExitCode::SUCCESS)
        }

        CliCommand::Register {
            id,
            kind,
            source,
            no_install,
        } => {
            let mut registry = ctx.load()?;
            let entry = ops::register(
                ctx,
                &mut registry,
                &id,
                kind.map(Kind::from),
                source.as_deref(),
                no_install,
            )?;
            println!(
                "  {} {}/{} as {}/{}",
                color.green("registered"),
                entry.kind,
                entry.id,
                entry.source,
                entry.id
            );
            Ok(ExitCode::SUCCESS)
        }

        CliCommand::Adopt {
            id,
            kind,
            from,
            no_install,
        } => {
            let mut registry = ctx.load()?;
            let entry = ops::adopt(
                ctx,
                &mut registry,
                &id,
                kind.map(Kind::from),
                from.as_deref(),
                no_install,
            )?;
            println!(
                "  {} {}/{} into {}/{}",
                color.green("adopted"),
                entry.kind,
                entry.id,
                entry.source,
                entry.id
            );
            Ok(ExitCode::SUCCESS)
        }

        CliCommand::Edit { id, kind } => {
            let registry = ctx.load()?;
            let path = ops::asset_file(ctx, &registry, &id, &kinds(&kind))?;
            ops::open_editor(&path)?;
            Ok(ExitCode::SUCCESS)
        }

        CliCommand::Completion { shell } => {
            let mut command = Args::command();
            clap_complete::generate(
                match shell {
                    Shell::Bash => clap_complete::Shell::Bash,
                    Shell::Zsh => clap_complete::Shell::Zsh,
                    Shell::Fish => clap_complete::Shell::Fish,
                },
                &mut command,
                "agency-manager",
                &mut std::io::stdout(),
            );
            Ok(ExitCode::SUCCESS)
        }

        CliCommand::Tui => {
            agency_manager_tui::run(ctx.clone())?;
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn primary_file(kind: Kind) -> &'static str {
    match kind {
        Kind::Skill => "SKILL.md",
        Kind::Agent => "",
        Kind::Plugin => "tui.tsx",
    }
}

fn list_command(
    ctx: &Context,
    color: &Color,
    names: &[String],
    kinds: &[Kind],
    check: bool,
    outdated: bool,
    json: bool,
) -> Result<ExitCode> {
    let registry = ctx.load()?;
    let statuses = ops::list(ctx, &registry, names, kinds, check, outdated)?;
    if json {
        println!("{}", output::statuses_json(&statuses));
    } else {
        output::print_statuses(&statuses, color);
    }
    if (outdated && !statuses.is_empty()) || (check && statuses.is_empty() && !names.is_empty()) {
        Ok(ExitCode::from(1))
    } else {
        Ok(ExitCode::SUCCESS)
    }
}

fn upstreams_command(
    ctx: &Context,
    color: &Color,
    command: Option<UpstreamsCommand>,
    json: bool,
) -> Result<ExitCode> {
    let registry = ctx.load()?;
    match command {
        None => {
            let groups = ops::upstreams(ctx, &registry)?;
            if json {
                println!("{}", output::upstreams_json(&groups));
            } else {
                output::print_upstreams(&groups, color);
            }
            Ok(ExitCode::SUCCESS)
        }
        Some(UpstreamsCommand::Unlink { repo, dry_run }) => {
            let report = ops::unlink_upstream(ctx, &registry, &repo, dry_run)?;
            let verb = if dry_run {
                color.yellow("would unlink")
            } else {
                color.yellow("unlinked")
            };
            for name in &report.install.removed {
                println!("  {verb} {name}");
            }
            for conflict in &report.install.conflicts {
                eprintln!(
                    "  {} {}/{}: {}",
                    color.red("conflict"),
                    conflict.kind,
                    conflict.id,
                    conflict.detail
                );
            }
            let label = report.matched.join(", ");
            if report.names.is_empty() {
                println!("  {} no assets to unlink from {label}", color.dim("ok"));
            } else if report.install.removed.is_empty() {
                println!("  {} no linked assets from {label}", color.dim("ok"));
            } else {
                println!(
                    "  {verb} {} asset(s) from {label}",
                    report.install.removed.len()
                );
            }
            if report.is_ok() {
                Ok(ExitCode::SUCCESS)
            } else {
                Ok(ExitCode::from(1))
            }
        }
    }
}

fn print_add(report: &ops::ResolveReport, color: &Color) {
    if let Some(error) = &report.error {
        eprintln!(
            "  {} {}: {error}",
            color.yellow("kept faulty repository"),
            report.repo
        );
        return;
    }
    if report.entries.is_empty() {
        println!(
            "  {} {} (no assets found)",
            color.dim("declared"),
            report.repo
        );
        return;
    }
    for entry in &report.entries {
        let rev = entry.rev().unwrap_or("-");
        println!(
            "  {} {}/{} at {} (vendored)",
            color.green("added"),
            entry.kind,
            entry.id,
            short(rev)
        );
        if let agency_manager_core::registry::Origin::Vendored { repo, path, .. } = &entry.origin {
            println!("  {repo}:{path}");
        }
    }
    if !report.skipped.is_empty() {
        for skipped in &report.skipped {
            println!("  {} {skipped}", color.yellow("skipped"));
        }
    }
}

fn exit_for_report(report: &agency_manager_core::install::InstallReport) -> ExitCode {
    if report.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn short(rev: &str) -> String {
    rev.chars().take(9).collect()
}
