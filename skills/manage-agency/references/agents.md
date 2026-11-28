# Agents

Agents live in `agents/authored/<id>.md` or `agents/vendored/<id>.md`. The
linkfarm is `${XDG_CONFIG_HOME:-~/.config}/opencode/agents/<id>.md`.

Create and link one with:

```console
$ agency-manager new <id> --kind agent --description "<when to use this agent>"
$ agency-manager install <id>
```

`new` scaffolds `agents/authored/<id>.md` and links it by default; pass
`--no-install` to skip linking, then use `install` when ready.

Frontmatter needs a `description` and a `mode`: `primary`, `subagent`, or
`all`. Write permissions in V2 form. Keep reusable procedure in the body, and
prefer a thin agent that delegates to a skill over duplicating skill text.

A new or modified agent should be an authored agent, registered and linked by
agency-manager. Vendored agents are read-only copies: change them upstream and
run `agency-manager update <id>`, never edit the vendored file in place.
