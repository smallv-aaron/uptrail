# uptrail — design

Date: 2026-12-24. Status: approved by the user (design as proposed in chat).

## Intent

NixOS configs collect temporary workarounds that wait on a fix in someone
else's project: a wrapped package, a local patch, a package pulled from
unstable. Each carries a "remove once upstream…" comment, and nobody
remembers to check. Other fixes you wait on never appear in the config at
all (a bug in a self-hosted app, a patch on a local checkout).

`uptrail` is a small Rust CLI that reads those tagged waits and says, for
each one, whether the thing it waits for has happened yet: merged, released,
or available in the nixpkgs (or flake input) you actually have locked. It
never edits files.

Why: the user wants a small, original, finished tool that NixOS users find
useful, which they use themselves on `~/nixos-config`, and that builds their
reputation in the Nix community. Not a money project.

## Goals

- Find tags in any text file of a repo (`.nix`, `.kdl`, `.lua`, `.toml`, …),
  whatever the comment syntax.
- Also read waits listed in `uptrail.toml` at the repo root, for fixes that
  have no line in the config.
- Resolve each wait against GitHub and report one status per wait.
- Know what "reached my nixpkgs" means for both cases: a nixpkgs PR (is the
  merge commit in my locked nixpkgs rev?) and a fix in another project (does
  my locked nixpkgs carry a package version that includes the fix's release?).
- Plain table output for people, `--json` for scripts, exit codes for CI.
- Work on the user's real config as the first test case.

## Non-goals (v1)

- GitLab, Codeberg, SourceHut. GitHub only; the reference format leaves room.
- Editing files, opening PRs, or removing workarounds.
- Sending notifications. Exit codes and JSON let cron/CI/systemd do that.
- A daemon or web UI.

## Anti-goals

- Reporting READY when the fix is not actually usable yet. A false READY
  makes someone delete a workaround and break their build. When unsure,
  say so (status `UNKNOWN` with a reason), never guess READY.
- Burning the GitHub rate limit on every run.

## Tag format

Anywhere in a line, in any comment style:

```
uptrail: github:OWNER/REPO#NUMBER [until=CONDITION] [pkg=ATTR] [input=NAME]
```

Examples from the user's config:

```nix
# uptrail: github:niri-wm/niri#4706 until=nixpkgs pkg=niri
# uptrail: github:mawww/kakoune#5593 until=nixpkgs pkg=kakoune-unwrapped
# uptrail: github:NixOS/nixpkgs#603364 until=nixpkgs
```

`uptrail.toml`:

```toml
[[wait]]
ref = "github:gitroomhq/postiz-app#2350"
until = "released"
note = "Instagram can't connect with a new Meta app"

[[wait]]
ref = "github:peteonrails/voxtype#1245"
until = "input"
input = "voxtype"
```

Conditions (`until=`):

| Condition  | READY when                                                        | Default for          |
|------------|-------------------------------------------------------------------|----------------------|
| `closed`   | issue closed / PR merged                                          | —                    |
| `merged`   | PR merged, or issue closed by a commit                            | other repos          |
| `released` | a GitHub release/tag of that repo contains the fix commit         | —                    |
| `nixpkgs`  | the locked nixpkgs input contains the fix (see below)             | `NixOS/nixpkgs` refs |
| `input`    | the locked flake input `input=` contains the fix commit           | —                    |

`input=` defaults to `nixpkgs`. Use `input=nixpkgs-unstable` for packages
taken from an unstable overlay.

Unknown keys or values are an error for that tag (reported, not fatal).

## Status values

In order of progress:

- `OPEN` — not merged/closed yet.
- `MERGED` — merged (or closed by a commit) but the condition needs more.
- `RELEASED` — in a release but not yet in the locked input.
- `UPDATE` — in the input's branch (e.g. `nixos-26.11`) but not the locked
  rev; `nix flake update` would make it READY.
- `READY` — the condition is met. The workaround can go.
- `UNKNOWN` — could not decide (closed without a commit, version can't be
  compared, API error); always with a reason.
- `INVALID` — the tag can't be parsed.

Every row also shows a short human detail, e.g. "released in v26.05, nixpkgs
has 26.05.1".

## How each condition is decided

1. **Fix commit.** PR: `merged`, `merge_commit_sha`. Issue: if closed, read
   the issue timeline; a `closed` event with a `commit_id` gives the fix
   commit. Closed without a commit → `closed` is satisfied, anything stronger
   is `UNKNOWN` ("closed without a linked commit; tag the PR instead").
2. **Contains check.** "Rev X contains commit C" = GitHub compare
   `C...X` returns status `ahead` or `identical`.
3. **released.** List the repo's releases (fall back to tags when there are
   no releases), newest first, limited to those published after the merge;
   find the oldest that contains C.
4. **nixpkgs, ref in NixOS/nixpkgs.** Contains check against the locked rev
   of the input. If not contained, contains check against the input's branch
   (`original.ref`) → `UPDATE` if yes. If the PR was merged into `master`
   or `staging*` and the input follows a release branch (`nixos-YY.MM`,
   `release-YY.MM`), and the branch doesn't contain it, the status stays
   `MERGED` with the detail "merged into master; nixos-26.11 needs a
   backport (or use input=nixpkgs-unstable)". This is the Immich case.
5. **nixpkgs, other repo.** Needs `pkg=` (else `INVALID`). Find the release
   as in 3 (none → `MERGED`). Read the package version from the locked
   input with
   `nix eval --raw --impure --expr '(builtins.getFlake "path:<repo>").inputs.<input>.legacyPackages.<system>.<pkg>.version'`.
   Compare versions after stripping a leading `v`, numerically by
   dot-separated parts. `>=` → READY; `<` → `RELEASED`; can't compare →
   `UNKNOWN`.
6. **input.** Contains check of C against the input's locked rev
   (input must be a `github` type input). Not contained but released →
   `RELEASED`.

Flake inputs are read from `flake.lock`: resolve the root input name to its
node (e.g. `nixpkgs` → `nixpkgs_2`), then `locked.rev`, `locked.owner/repo`
and `original.ref`.

## CLI

```
uptrail check [PATH]        scan PATH (default: current dir), resolve, print
uptrail list  [PATH]        print found tags, no network
  --json                   machine-readable output
  --offline                use the cache only
  --refresh                ignore the cache
```

Exit codes for `check`: `0` nothing ready, `1` at least one READY or
UPDATE, `2` errors (bad tags, API failures). Worst wins: 2 over 1.

Output (text):

```
READY    nix/desktop/niri.nix:8      niri-wm/niri#4706      released in v26.05; nixpkgs has 26.05
WAIT     home/editors.nix:17         mawww/kakoune#5593     MERGED: not in a release yet
UPDATE   uptrail.toml                 NixOS/nixpkgs#603364   in nixos-26.11, not in your lock
```

## Auth, caching, limits

- Token from `GITHUB_TOKEN`, else `gh auth token`, else unauthenticated
  (warn about the 60/hour limit).
- Cache HTTP JSON responses in `$XDG_CACHE_HOME/uptrail/` keyed by URL, 1 hour
  TTL. Compare results that say "contains" are permanent (they can't change).
- Requests run sequentially in v1; a typical config has under 20 tags.
- Follow HTTP redirects: renamed repos (YaLTeR/niri → niri-wm/niri) answer
  with 301.
- Releases come with `published_at`; when a repo has no releases, check the
  newest 30 tags instead.
- `<system>` in the `nix eval` call is `builtins.currentSystem`.

## Scanning

Walk the tree with `.gitignore` respected (the `ignore` crate), skip binary
files and `flake.lock`. Match `uptrail:` followed by the reference anywhere in
a line.

## Approaches considered

1. **Rust CLI calling the GitHub REST API (chosen).** One static binary,
   packages cleanly in nixpkgs, fast, works in CI. More code than a script.
2. **Shell script around `gh api` and `jq`.** Quickest to write, but the
   version/commit logic gets unreadable and it's hard to test.
3. **Extend nixpkgs' pr-tracker.** Only covers nixpkgs PRs, a web service,
   not per-config.

## Decided by the user

- Rust CLI; tracks both config comments and a separate `uptrail.toml` list.
- Location: `~/Projects/uptrail`.
- Statuses and output shape as sketched; never edits files; GitHub first.

## Builder's calls (marked as such)

- Crates: `clap`, `serde`, `serde_json`, `toml`, `ureq` (blocking HTTP),
  `ignore`, `regex`, `anyhow`. No async runtime.
- GitHub access behind a trait so resolution logic is tested with a fake.
- Exit-code scheme above; `UPDATE` counts as actionable.
- Repo ships a `flake.nix` (dev shell + package via `rustPlatform`).
- Tag the user's existing workarounds in `~/nixos-config` as the last step,
  as a separate commit there.
