---
name: manage-agency
description: >-
  Manage the skills, agents and OpenCode plugins on this machine through
  agency-manager and its managed git repository at ~/.config/agency-manager/.
  Use this skill whenever the user mentions agency-manager or agency.toml, asks
  to create, edit, find, discover, install, link, unlink, adopt, rewire, add,
  update or remove a skill, an agent or an OpenCode plugin, asks to inspect or
  fix foreign, unlinked, stale or conflicting links in a linkfarm, decides
  where an asset should live, or otherwise manages these assets, even when
  another skill such as skill-creator or find-skills is driving the main
  workflow. Prefers the managed repository over files written directly into a
  harness directory.
metadata:
  version: "3.1"
---

# Manage agency assets

`agency-manager` is the source of truth for skills, agents and OpenCode
plugins on this machine. It owns one managed git repository, the `agency.toml`
registry, a type-first layout, and three linkfarms that make assets active.

```
~/.config/agency-manager/
├── agency.toml                 # schema 2 registry, one section per asset
├── skills/
│   ├── vendored/<id>/          # pinned upstream copy
│   └── authored/<id>/          # skill written and maintained here
├── agents/
│   ├── vendored/<id>.md        # pinned upstream copy
│   └── authored/<id>.md        # agent written and maintained here
└── plugins/
    ├── vendored/<id>/          # pinned upstream copy
    └── authored/<id>/          # plugin written and maintained here

~/.agents/skills/<id>                                   -> skills/<source>/<id>
${XDG_CONFIG_HOME:-~/.config}/opencode/agents/<id>.md   -> agents/<source>/<id>.md
${XDG_CONFIG_HOME:-~/.config}/opencode/plugins/<id>     -> plugins/<source>/<id>
```

The layout is type first and provenance second. `authored` assets are written
and maintained in the managed repository. `vendored` assets are read-only
copies of an upstream repository, pinned by `repo`, `path`, `branch` and `rev`.

## Common rules

- Check that the managed repository exists before deciding where an asset
  goes: `test -f ~/.config/agency-manager/agency.toml`, or run
  `agency-manager list`.
- Search the managed repository first. A suitable asset may already be
  installed and linked. `list` shows a KIND column and accepts `--kind`:
  `agency-manager list`, `agency-manager list --kind plugin`, and
  `agency-manager list <query>`.
- Use `agency-manager add` for assets that already exist upstream. It records
  the repository, path and a pinned revision so updates stay reviewable.
  Adding is vendor-only by default; pass `--link` to link immediately, or run
  `agency-manager install <id>` later.
- Create authored assets with `agency-manager new <id> --kind skill|agent|plugin`.
  It scaffolds below the matching `authored/` directory, registers the asset
  in `agency.toml`, and links it into its linkfarm. Use
  `agency-manager edit <id>` to open the primary file.
- Never create real files or directories directly in a linkfarm or in a
  harness directory. A real entry there collides with the managed link and
  silently forks the asset from its source. Harness directories include
  `~/.config/opencode/skills/`, `~/.claude/skills/`, project
  `.opencode/skills/`, and project `.claude/skills/`.
- Keep provenance honest. Authored assets are yours to edit. Vendored assets
  are read-only copies: change them upstream and run `agency-manager update
  <id>`, or pin a different revision with `agency-manager update --to`. Use
  `agency-manager sync <id>` to re-vendor at the existing pin.
- Use a lowercase hyphenated id of at most 64 characters. Give every asset a
  description that says both what it does and when it should be used.

### When there is no managed repository

If `~/.config/agency-manager/agency.toml` does not exist, ask the user where
the asset should live and run `agency-manager init` rather than writing into a
harness directory. `init` asks for the managed directory in a terminal and
defaults to `~/.config/agency-manager`; it creates the full three-kind layout
and an empty schema-2 `agency.toml`.

## Route by kind

Read exactly one reference that matches what the user is asking about:

- **Skill** — read `references/skills.md`.
- **Agent** — read `references/agents.md`.
- **Plugin** — read `references/plugins.md`.

Do not read all three by default. Read another reference only when the task
genuinely spans kinds, such as creating a skill and an agent that work
together.
