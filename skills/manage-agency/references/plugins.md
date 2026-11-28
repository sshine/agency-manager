# Plugins

Plugins live in `plugins/authored/<id>/` or `plugins/vendored/<id>/`. The
linkfarm is `${XDG_CONFIG_HOME:-~/.config}/opencode/plugins/<id>`.

Create and link one with:

```console
$ agency-manager new <id> --kind plugin --description "<what the plugin does>"
$ agency-manager install <id>
```

`new` scaffolds `plugins/authored/<id>/package.json` and `tui.tsx` and links
the directory by default; pass `--no-install` to skip linking.

A plugin directory needs a `package.json` that exports `./tui`. A plugin with
server-side work also exports `./server`, points `.` at that server entry, and
may share the RPC contract through `./rpc`. See the agency repository's
`AGENTS.md` for the entry-point, teardown, and ownership rules. Typecheck and
lint before linking, for example with the repository's `just` recipes.

A new or modified plugin should be an authored plugin, registered and linked
by agency-manager. Vendored plugins are read-only copies: change them upstream
and run `agency-manager update <id>`, never edit the vendored plugin in place.
