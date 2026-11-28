# Skills

Skills live in `skills/authored/<id>/` or `skills/vendored/<id>/`. The
linkfarm is `~/.agents/skills/<id>`. A skill directory contains `SKILL.md` and
may contain siblings such as `references/`, `scripts/`, and `templates/`.

A new or modified skill should be an authored skill, registered and linked by
agency-manager. Do not leave the only copy in a harness directory.

## Working with other skills

This reference adds agency-manager's storage, installation, and provenance
rules to whatever skill drives the task. When another skill applies, follow
its process and use these rules for where the asset lives and how it is
installed. Do not duplicate or replace that skill's workflow.

- **skill-creator**: keep its interview, drafting, testing, and evaluation
  loop. When it is time to write the skill, create the copy in the managed
  repository. Do not let it write the final skill into a harness directory or
  leave it unmanaged.
- **find-skills or another discovery skill**: keep its search, quality checks,
  and user approval steps. When the user agrees to install a skill, install it
  with `agency-manager add` rather than a competing package manager.
- **A harness's skill installer**: if it already created a real directory in a
  harness directory, adopt or vendor that skill into agency-manager and remove
  the duplicate, so the machine has one owner for the asset.

## Finding an installed skill

Search the managed repository first, because something suitable may already be
installed and linked:

```console
$ agency-manager list --kind skill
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
$ agency-manager add <owner/repo> --kind skill --link      # skills only
```

Adding is vendor-only by default: the copy is registered and pinned but not
linked into the linkfarms. Pass `--link` when the user wants the skill
available immediately, or run `agency-manager install <id>` later.

Discovery covers all three kinds unless `--kind` is given. Skills are
directories containing `SKILL.md`, anywhere in the repository. The same name
may appear once per kind without a prefix; a second skill with the same name
gets `<repo-basename>-<name>` for vendored assets or `<source>-<name>`
otherwise. Use `--as <id>` to choose the id of a single `add`ed skill.

If the repository contains many skills, pass the path for the one the user
wants. `agency-manager upstreams` shows the source repositories behind the
registry, and `agency-manager upstreams unlink <repo>` removes every link from
one repository without deleting its files.

## Adding a local skill

Use the operation that matches where the skill currently lives:

```console
$ agency-manager add <owner/repo> <path>       # already upstream; vendor it
$ agency-manager adopt <id> --kind skill       # a real entry in the linkfarm
$ agency-manager register <id> --kind skill    # already below skills/
```

`adopt` moves an existing real skill into `skills/authored/`, registers it, and
replaces the original with a link. `register` only adds a registry entry for a
skill that is already inside the managed repository.

## Creating a skill

```console
$ agency-manager new <id> --kind skill --description "<what it does and when to use it>"
$ agency-manager edit <id>
```

`new` writes `skills/authored/<id>/SKILL.md`, registers it in `agency.toml`,
and links it into `~/.agents/skills/<id>`. If a skill creator needs a concrete
directory, give it:

```
~/.config/agency-manager/skills/authored/<id>/SKILL.md
```

Prefer `agency-manager new` over creating that directory by hand. If the
directory already exists, use `agency-manager register <id> --kind skill`.

## SKILL.md conventions

- Make the frontmatter `name` match the directory id. Use a lowercase
  hyphenated id of at most 64 characters.
- Write a `description` that says both what the skill does and when an agent
  should use it.
- Keep `SKILL.md` short and put details in sibling files. Load longer
  material progressively: a short entrypoint plus `references/<topic>.md` per
  topic, and `scripts/` or `templates/` for runnable or copied files.
- Reference sibling files by relative path from `SKILL.md` and say when to
  read or run each one.

### Harness directories

Do not create real skill directories in `~/.config/opencode/skills/`,
`~/.claude/skills/`, a project's `.opencode/skills/`, or `.claude/skills/`.
Those directories may receive managed links; a real directory at the same path
collides with the link and forks the skill from its source.

A project-local skill is appropriate only when the user explicitly wants the
skill in one repository. Otherwise create it in the managed repository. Use a
harness's global directory only if the user declines agency-manager, and
explain that updates and provenance are then manual.

## Maintaining skills

```console
$ agency-manager list --kind skill        # local inventory and linked state
$ agency-manager status --kind skill      # also check upstream behind counts
$ agency-manager update <id>              # move the pin to the branch head
$ agency-manager sync <id>                # re-vendor at the existing pin
$ agency-manager install <id>             # restore links in the linkfarms
$ agency-manager remove <id>              # unregister and remove the link
```

Do not edit a vendored skill directly. Change the upstream repository and run
`agency-manager update`, or pin a different revision with
`agency-manager update --to`.
