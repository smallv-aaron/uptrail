# uptrail

Your NixOS config is full of workarounds waiting on someone else's fix: a
wrapped package, a local patch, a package pulled from unstable. Each has a
"remove once upstream…" comment, and nobody remembers to check.

uptrail reads those waits and tells you, for each one, whether the fix has
arrived: merged, released, or in the nixpkgs (or flake input) you actually
have locked. It never edits your files.

```
$ uptrail check ~/nixos-config
MERGED   home/editors.nix:19      mawww/kakoune#5600         not in a release yet
MERGED   nix/desktop/niri.nix:11  niri-wm/niri#4706          not in a release yet
MERGED   uptrail.toml:4           NixOS/nixpkgs#603364       merged into master; nixos-26.11 needs a backport (or use input=nixpkgs-unstable)
OPEN     uptrail.toml:9           peteonrails/voxtype#1245   open
OPEN     uptrail.toml:15          gitroomhq/postiz-app#2350  open
```

…and once a fix lands:

```
READY    nix/desktop/niri.nix:11  niri-wm/niri#3713  released in v26.04; nixpkgs has 26.04
```

## Install

```
nix run github:smallv-aaron/uptrail -- check
```

or add the flake's `packages.default` to your config. `nix develop` gives a
shell with cargo for hacking on it.

## Tagging a workaround

Put a tag in any comment, in any file (Markdown files and `flake.lock` are
skipped):

```nix
# Remove once a Kakoune release includes the fix.
# uptrail: github:mawww/kakoune#5600 until=nixpkgs pkg=kakoune-unwrapped
```

```
uptrail: github:OWNER/REPO#NUMBER [until=CONDITION] [pkg=ATTR] [input=NAME]
```

A full `https://github.com/OWNER/REPO/pull/N` (or `/issues/N`) link works too.
Anything after the last `key=value` is ignored, so `*/` or `-->` can close
the comment.

Fixes you wait on that have no line in the config go in `uptrail.toml` at
the root:

```toml
[[wait]]
ref = "github:gitroomhq/postiz-app#2350"
until = "released"
note = "Postiz Instagram can't connect with a new Meta app"
```

## Conditions

| `until=`   | Done when                                                         | Default for          |
|------------|-------------------------------------------------------------------|----------------------|
| `closed`   | the issue is closed / the PR is merged                            |                      |
| `merged`   | the PR is merged, or the issue was closed by a commit             | other repos          |
| `released` | a release (or tag) of that repo contains the fix                  |                      |
| `nixpkgs`  | your locked nixpkgs has it (see below)                            | `NixOS/nixpkgs` refs |
| `input`    | the locked flake input `input=` contains the fix commit           |                      |

`input=` defaults to `nixpkgs`; use `input=nixpkgs-unstable` for packages
taken from an unstable overlay.

`until=nixpkgs` means two different things:

- **A nixpkgs PR:** is the merge commit in your locked nixpkgs? If it's in
  your branch (say `nixos-26.11`) but not your lock, you get `UPDATE`. If it
  was merged into `master` and your branch is a release branch, uptrail says
  it needs a backport.
- **Any other project:** needs `pkg=`. uptrail finds the first release
  containing the fix and compares it with `pkg.version` in your locked
  nixpkgs (via `nix eval`).

Issues closed by a pull request (not a commit) can only be checked with
`until=closed`; tag the pull request instead.

## Statuses and exit codes

| Status     | Meaning                                                    |
|------------|------------------------------------------------------------|
| `OPEN`     | not merged or closed yet                                   |
| `MERGED`   | merged, but not as far as `until=` asks                    |
| `RELEASED` | in a release, not in your lock yet                         |
| `UPDATE`   | in your input's branch; `nix flake update` makes it READY  |
| `READY`    | done: the workaround can go                                |
| `UNKNOWN`  | can't decide (with the reason)                             |
| `INVALID`  | the tag can't be parsed                                    |

`uptrail check` exits `0` when nothing needs doing, `1` when something is
READY or needs an UPDATE, and `2` on bad tags or errors. `--json` prints the
rows as JSON; `uptrail list` prints the tags without asking GitHub.

## Warnings at rebuild

`nixos-rebuild` evaluates offline, so it can't ask GitHub. Instead,
`uptrail check --write` saves what it learned to `uptrail.status.json`:
for each wait, the condition under which the fix is in (niri ≥ 26.05,
nixos-26.11 locked after the backport landed, voxtype pinned to ≥ v1.4.0).
A module checks those conditions against your real lock on every
evaluation:

```nix
# flake.nix
inputs.uptrail.url = "github:smallv-aaron/uptrail";

# in your NixOS configuration (or Home Manager: homeManagerModules.default;
# use one, or each warning shows twice)
imports = [ inputs.uptrail.nixosModules.default ];
uptrail.flake = inputs.self;
```

Then the rebuild after `nix flake update` brings in a fix says so:

```
evaluation warning: uptrail: nix/desktop/niri.nix:11: niri-wm/niri#4706 is fixed in niri 26.05, and nixpkgs has 26.05.1; the workaround can go
```

- `git add uptrail.status.json` once: flakes only see tracked files. Later
  updates show up without committing.
- Refresh the file now and then: from a weekly timer, CI, or by hand. A stale
  file only means a later warning, never a wrong one; a fix that hasn't
  reached anything your lock could pick up has no entry at all.
- When a check fails (no network, rate limit), the tag keeps its previous
  entry.

## GitHub access

uptrail uses `GITHUB_TOKEN`, else your `gh auth token`, else no token (60
requests an hour). Answers are cached for an hour in
`$XDG_CACHE_HOME/uptrail` (a "yes, it contains the fix" answer is kept for
good). `--offline` uses only the cache; `--refresh` ignores it.

## Contributing

Issues and pull requests are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

MIT
