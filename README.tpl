# agency-manager

Manage agent skills, agents and OpenCode plugins from a declarative
`agency.toml` registry. Vendored assets are copied from upstream git
repositories at a pinned commit; authored assets live in the same managed
directory; everything is symlinked into the linkfarm its kind expects.

The point is to stop copying skills, agents and plugins by hand.
`agency-manager` records where each vendored asset came from, keeps the copy
reviewable in git, and reports how far behind upstream both the repository and
the asset's own path are.

```
~/.config/agency-manager/
├── agency.toml
├── skills/
│   ├── vendored/<id>/    # pinned upstream copies
│   └── authored/<id>/    # written here
├── agents/
│   ├── vendored/<id>.md
│   └── authored/<id>.md
└── plugins/
    ├── vendored/<id>/
    └── authored/<id>/

~/.agents/skills/<id>                       -> skills/<source>/<id>
$XDG_CONFIG_HOME/opencode/agents/<id>.md    -> agents/<source>/<id>.md
$XDG_CONFIG_HOME/opencode/plugins/<id>      -> plugins/<source>/<id>
```

Run `agency-manager` with no arguments for a promptui dashboard. The same
operations are available as subcommands.

## Installation

```
nix run github:sshine/agency-manager
nix profile install github:sshine/agency-manager
cargo install --path crates/agency-manager-cli
```

You can download prebuilt [static binaries for x86_64 and aarch64 Linux][releases].

[releases]: https://github.com/sshine/agency-manager/releases

`git` must be on `PATH`; agency-manager drives it to fetch origins and walk
history. The Nix package wraps the binary so this is already taken care of.

### NixOS / Nix system-manager

The flake exports an overlay, so a NixOS configuration can take agency-manager
as an ordinary attribute of `pkgs`:

```nix
{
  inputs = {
    nixpkgs.url = "https://nixos.org/channels/nixpkgs-unstable/nixexprs.tar.xz";

    agency-manager = {
      url = "github:sshine/agency-manager";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    { nixpkgs, agency-manager, ... }:
    {
      nixosConfigurations.example = nixpkgs.lib.nixosSystem {
        modules = [
          (
            { pkgs, ... }:
            {
              nixpkgs.overlays = [ agency-manager.overlays.default ];
              environment.systemPackages = [ pkgs.agency-manager ];
            }
          )
        ];
      };
    };
}
```

For a prebuilt binary instead of a source build, use
`(agency-manager.packages.${system}).agency-manager-bin`. The release is pinned
in `nix/binary.nix`.

The flake works with [system-manager] too. The example below shows both how to
install agency-manager with system-manager and how to use the prebuilt
`agency-manager-bin` package, so no Rust toolchain enters the build closure:

```nix
{
  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

    system-manager = {
      url = "github:numtide/system-manager";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    agency-manager = {
      url = "github:sshine/agency-manager";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    {
      nixpkgs,
      system-manager,
      agency-manager,
      ...
    }:
    {
      systemConfigs.default = system-manager.lib.makeSystemConfig {
        modules = [
          (
            { pkgs, ... }:
            {
              nixpkgs.hostPlatform = "x86_64-linux";
              environment.systemPackages = [
                agency-manager.packages.${pkgs.stdenv.hostPlatform.system}.agency-manager-bin
              ];
            }
          )
        ];
      };
    };
}
```

[system-manager]: https://github.com/numtide/system-manager

## Quick start

```console
$ agency-manager init
$ agency-manager add sshine/skills agentic-playwright-nix
$ agency-manager add git@github.com:sshine/skills.git --link   # a whole collection
$ agency-manager status
KIND   NAME                     ORIGIN    LINK    REV      BEHIND  PATH
skill  agentic-playwright-nix   vendored  linked  84a1a07  12/3    sshine/skills:agentic-playwright-nix

$ agency-manager new my-skill --description "What this skill does and when to use it"
$ agency-manager new turn-timer --kind plugin --description "A live turn timer"
$ agency-manager update
```

Adding vendors assets without linking them. Pass `--link` to link the new
assets immediately, or run `agency-manager install` later. This keeps a whole
upstream collection out of the active linkfarms until you choose what to use.

Discovery and operations cover all three kinds by default. `--kind
skill|agent|plugin` narrows them and may be repeated or comma-separated.

`BEHIND` is `repo/path`: commits on the tracked branch since the pin, and how
many of those touch the asset's path. `agency-manager update` moves the pin to
the branch head; `agency-manager sync` re-vendors at the existing pin.
`sync --check` and `list --outdated` exit non-zero, so they work in CI.

`agency-manager upstreams` groups the registry by source repository:

```console
$ agency-manager upstreams
REPO                                    ASSETS  LINKED
git@github.com:anthropics/skills.git    16      2
git@github.com:sshine/skills.git        7       1
```

`agency-manager upstreams unlink <repo>` removes the links for every asset from
that repository in one step, across all three kinds, while keeping the vendored
files and registry entries. A shorthand such as `sshine/skills` matches the
recorded SSH URL.

## Registry

```toml
schema = 2

[skills.agentic-playwright-nix]
source = "vendored"
repo = "sshine/skills"
path = "agentic-playwright-nix"
branch = "main"
rev = "84a1a07..."

[skills.blog-post]
source = "authored"

[agents.think]
source = "authored"

[plugins.turn-timer]
source = "authored"
```

The section key is the id. `source` names the directory below the kind. An
entry with `repo`, `path`, `branch` and `rev` is vendored; an entry with only
`source` is authored. Vendored copies are committed to the managed git
repository; the origin cache is disposable.

When a same-kind collision forced a prefixed id, the original logical name is
stored beside the section key:

```toml
[plugins.mped-skills-justfile-hygiene]
source = "vendored"
name = "justfile-hygiene"
repo = "eisbaw/mped-skills"
path = "skills/justfile-hygiene"
branch = "main"
rev = "7338808..."
```

A repository that contains assets is discovered in every selected kind: skills
are directories with `SKILL.md`, agents are `*.md` files below `agents/`, and
plugins are immediate subdirectories of `plugins/` with a `package.json`. A
repository that cannot be reached, or that contains nothing, is kept as a
repository declaration instead of being rejected:

```toml
[skills.sshine-skills]
source = "vendored"
kind = "repository"
repo = "git@github.com:sshine/skills.git"
path = "."
status = "no skills found"
```

Repository declarations show up as `repo` or `faulty`, never block operations on
healthy assets, and can be retried with `sync` or by adding the repository
again.

A name may repeat across kinds, because the linkfarms are separate. The CLI
resolves an exact id first, then a unique logical name; anything else fails with
the `kind/id` candidates and asks for `--kind`.

## Origin cache

Upstream repositories are bare mirrors under
`$XDG_CACHE_HOME/agency-manager/origins/`, named by transport, host, transport
user, namespace and repository:

```
git+https/github.com/anonymous/sshine/skills.git
git+ssh/github.com/git/sshine/skills.git
git+file/localhost/anonymous/home/sshine/repos/foo.git
```

Every component is percent-encoded, so the path is reversible and unambiguous.
The cache is safe to delete; it is never the source of truth.

## TUI

The dashboard has a tab bar above one table, a compact detail pane, and every
shortcut visible in the keybar:

```
a add   n new   u update (U all)   s sync (S all)   i install (I all)
x uninstall   o adopt   d remove   e edit   Enter view   Tab tabs   / filter   v upstreams   ? help   q quit
```

The tabs are All, Skills, Plugins and Agents, in that order. Each label counts
vendored, authored, unregistered and repository assets; Tab cycles the tabs,
and the active tab scopes the table and the `U`, `S` and `I` operations. All is
the aggregate of the three kinds. The detail pane shows a three-line
description and the essentials: origin, link state, source, version and
upstream behind counts. Press Enter to open the selected asset in a scrollable
viewer (`j`/`k`, arrows, Page Up/Page Down, `g`/`G`; `q` or Esc closes); `e`
still opens the primary file in `$EDITOR`. Destructive actions ask for
confirmation.

Adding a repository returns immediately: the fetch runs in the background with a
network meter, and a failure stays in the list as a `faulty` entry rather than
closing the dialog with an error. The add form's link toggle starts off, so a
new repository is vendored without flooding the linkfarms; the off state is
labelled "vendor only; do not link". Turn it on with Space to link the new
assets. The form also accepts a kind filter and an `as` id for a single
discovered asset.

Press `v` for the upstream overview. It lists every source repository with its
asset and link counts across kinds. Pressing Enter unlinks every asset from the
selected upstream, while leaving its vendored files and registry entries in
place. Upstream checks also run in the background. Press Enter on an asset to
see its pin, upstream path and managed path in the viewer.

On first run, initializing the managed directory also offers to vendor
agency-manager's own `manage-agency` skill from `sshine/agency-manager`. That
skill teaches agents to create new skills, agents and plugins in the managed
repository, to look for existing assets there first, and to install discovered
assets with `agency-manager add` instead of copying them into a harness
directory.

Optional setup questions are asked once. Answers live in
`$XDG_STATE_HOME/agency-manager/state.toml` by default
(`~/.local/state/agency-manager/state.toml`), keyed by managed root. A question
is asked again only when it is new or its version changes. Use `--state-dir` to
put this file elsewhere.

## CLI

{{readme}}

## License

MIT OR Apache-2.0.
