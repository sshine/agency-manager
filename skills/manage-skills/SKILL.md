---
name: manage-skills
description: >-
  Keep agent skills, agents and OpenCode plugins in agency-manager's managed
  repository and use agency-manager to create, find, install, update, and
  remove them. Use this skill whenever the user asks to create a skill, edit
  an existing skill, find or discover a skill, install or add a skill from a
  repository, decide where a skill should live, or manage the skills on this
  machine, even when another skill such as skill-creator or find-skills is
  handling the main workflow. Prefers the agency-manager managed repository at
  ~/.config/agency-manager/ when it exists.
metadata:
  version: "2.0"
---

# Manage skills

`agency-manager` is the source of truth for skills, agents and OpenCode
plugins on this machine. It keeps a managed git repository at
`~/.config/agency-manager/` and symlinks active assets into three linkfarms.

```
~/.config/agency-manager/
├── agency.toml
├── skills/
│   ├── vendored/<id>/    # pinned upstream copies
│   └── authored/<id>/    # skills written here
├── agents/
│   ├── vendored/<id>.md
│   └── authored/<id>.md
└── plugins/
    ├── vendored/<id>/
    └── authored/<id>/

~/.agents/skills/<id>                          -> skills/<source>/<id>
$XDG_CONFIG_HOME/opencode/agents/<id>.md       -> agents/<source>/<id>.md
$XDG_CONFIG_HOME/opencode/plugins/<id>         -> plugins/<source>/<id>
```

Check that the managed repository exists before deciding where anything goes:

```console
$ test -f ~/.config/agency-manager/agency.toml && echo managed
$ agency-manager list
```

This skill adds agency-manager's storage, installation, and provenance rules
to whatever skill is driving the task. When another skill such as
`skill-creator` or `find-skills` applies, follow its process for the actual
work and use the rules here for where the asset lives and how it is installed.
Do not duplicate or replace that skill's workflow.

## Working with other skills

- **skill-creator**: keep its interview, drafting, testing, and evaluation
  loop. When it is time to write the skill, create or edit the copy in the
  managed repository. Do not let it write the final skill into a harness
  directory or leave it unmanaged.
- **find-skills or another discovery skill**: keep its search, quality checks,
  and user approval steps. When the user agrees to install a skill, install it
  with `agency-manager add` rather than a competing package manager.
- **A harness's skill installer**: if it already created a real directory in a
  harness directory, adopt or vendor that skill into agency-manager and remove
  the duplicate, so the machine has one owner for the asset.

## Finding an asset

Search the managed repository first, because something suitable may already be
installed and linked. `list` shows a KIND column and accepts `--kind`:

```console
$ agency-manager list
$ agency-manager list --kind plugin
$ agency-manager list <query>
```

If nothing suitable exists, use the discovery skill the user has. For example,
`find-skills` searches the open ecosystem with `npx skills find`. Verify
quality and let the user choose before installing.

When the user chooses a skill, install it with agency-manager instead of
`npx skills add`. Agency-manager records the upstream repository, the path, and
a pinned revision, and makes updates reviewable:

```console
$ agency-manager add <owner/repo> <path/to/skill>          # one skill, vendor only
$ agency-manager add <owner/repo>                          # every asset it finds
$ agency-manager add anthropics/skills skills/skill-creator --link
$ agency-manager add <owner/repo> --kind agent --link      # agents only
```

Adding is vendor-only by default: the copy is registered and pinned but not
linked into the linkfarms. Pass `--link` when the user wants the asset
available immediately, or run `agency-manager install <id>` later.

Discovery covers all three kinds unless `--kind` is given:

- skills: directories containing `SKILL.md`, anywhere in the repository;
- agents: `*.md` files below `agents/`, or a single `.md` file passed as the path;
- plugins: immediate subdirectories of `plugins/` with a `package.json`, or a
  plugin directory passed as the path.

The same name may appear once per kind without a prefix. A second asset of the
same kind gets a prefixed id: `<repo-basename>-<name>` for vendored assets, or
`<source>-<name>` otherwise. Use `--as <id>` to choose the id of a single
`add`ed asset.

If the repository contains many assets, pass the path for the one the user
wants. `agency-manager upstreams` shows the source repositories behind the
registry, and `agency-manager upstreams unlink <repo>` removes every link from
one repository without deleting its files.

## Adding a local asset

Use the operation that matches where the asset currently lives:

```console
$ agency-manager add <owner/repo> <path>   # already upstream; vendor it
$ agency-manager adopt <id>                # a real entry in a linkfarm
$ agency-manager register <id>             # already below skills/, agents/ or plugins/
```

`adopt` moves an existing real asset into the matching `authored/` directory,
registers it, and replaces the original with a link. It detects a skill
directory, an agent file, or a plugin directory; pass `--kind` if several
match. `register` only adds a registry entry for an asset that is already
inside the managed repository.

Do not create real skill or plugin directories directly in a linkfarm or in a
harness directory such as `~/.config/opencode/skills/`, `~/.claude/skills/`,
`.opencode/skills/`, or `.claude/skills/`. A real directory there collides with
the link and silently forks the asset from its source.

## Where a new asset belongs

If the managed repository exists, create the asset there. Use the manager so
the registry and link stay in sync:

```console
$ agency-manager new <id> --kind skill --description "<what it does and when to use it>"
$ agency-manager new <id> --kind agent --description "<when to use this agent>"
$ agency-manager new <id> --kind plugin --description "<what the plugin does>"
$ agency-manager edit <id>
```

This writes the scaffold below `skills/authored/`, `agents/authored/` or
`plugins/authored/`, registers it in `agency.toml`, and links it into its
linkfarm. If a skill creator needs a concrete directory, give it:

```
~/.config/agency-manager/skills/authored/<id>/SKILL.md
```

Prefer `agency-manager new` over creating that directory by hand. If the
directory already exists, use `agency-manager register <id>` instead.

### When there is no managed repository

If `~/.config/agency-manager/agency.toml` does not exist, ask the user where
the asset should live. Offer these options in order:

1. **Managed asset (recommended)** — run `agency-manager init` (or the
   `agency-manager` TUI and initialize it), then `agency-manager new <id>`.
   The asset lives in the managed repository and is available everywhere.
2. **Vendored asset** — for something that already exists upstream, use
   `agency-manager add owner/repo path` instead of copying it by hand.
3. **Project-local skill** — only when the user explicitly wants the skill in
   one repository. Use that harness's project directory, such as
   `.opencode/skills/<id>/` or `.claude/skills/<id>/`.
4. **Unmanaged global skill** — the harness's global directory. Use this only
   if the user declines agency-manager; explain that updates and provenance are
   then manual.

`init` asks for the managed directory when run in a terminal, defaulting to
`~/.config/agency-manager`. It creates the full three-kind layout and an empty
schema-2 `agency.toml`.

## Conventions

- Use a lowercase hyphenated id, at most 64 characters.
- A skill: put `SKILL.md` in `skills/<source>/<id>/` and make the frontmatter
  `name` match the id. Put longer references or scripts in sibling files.
- An agent: one Markdown file at `agents/<source>/<id>.md` with a
  `description` and `mode: subagent` (or `primary`).
- A plugin: `plugins/<source>/<id>/` with a `package.json` whose
  `exports["./tui"]` points at the TUI entry point, usually `tui.tsx`.
- Give every asset a `description` that says both what it does and when it
  should be used.
- Do not edit a vendored asset directly. Change the upstream repository and run
  `agency-manager update`, or pin a different revision with
  `agency-manager update --to`.

## Maintaining existing assets

```console
$ agency-manager list                 # local inventory, kinds, linked state
$ agency-manager status               # also check how far upstream is behind
$ agency-manager update [id...]       # move pins to the branch head and re-vendor
$ agency-manager sync [id...]         # re-vendor at the existing pin
$ agency-manager install [id...]      # restore links in all three linkfarms
$ agency-manager remove <id>          # unregister and remove the link
```

`--kind` narrows any of these. Run `agency-manager` with no arguments to use
the interactive dashboard. It exposes the same operations with every shortcut
in the keybar, including a kind filter on `f`.
