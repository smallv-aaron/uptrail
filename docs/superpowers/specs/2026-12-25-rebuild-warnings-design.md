# Rebuild-time warnings

## Why

A Reddit reply to the uptrail announcement: "the main thing I would want is
that this fires on rebuild-switch eval to throw a warning that the pin is no
longer necessary. I don't want a separate command to run."

`nixos-rebuild` evaluates purely and offline: no GitHub, no `gh`, no
`~/.cache`. A warning at rebuild can only use the flake's own files, its
locked inputs and their package versions.

## Approaches

- **A (chosen): uptrail writes conditions, Nix checks them.** `uptrail check
  --write` records, per tag, the condition under which the fix is in (a
  package version, a branch commit date, a pinned tag). A module evaluates
  those against the real lock on every rebuild and adds `warnings`.
- B: hand-written conditions in Nix (`fixedIn = "26.05"`). Pure and simple,
  but you only learn `fixedIn` from upstream, which is uptrail's job.
- C: `--impure` eval reading uptrail's cache. Breaks pure flakes. Rejected.

## Design

`uptrail check --write` writes `uptrail.status.json` at the scanned root
(only when its content changes; no timestamps, so diffs stay quiet):

```json
{ "version": 1,
  "waits": [
    { "location": "nix/desktop/niri.nix:11", "ref": "niri-wm/niri#4706", "note": null,
      "fixed": { "kind": "pkg", "input": "nixpkgs", "pkg": "niri", "version": "26.05" } } ] }
```

`fixed` kinds, and when Nix warns:

| kind | written when | Nix warns when |
|---|---|---|
| `always` (`detail`) | until=closed/merged/released is READY; an input pinned without a ref is READY | always |
| `pkg` (`input`, `pkg`, `version`) | until=nixpkgs for a non-nixpkgs repo, once a release has the fix | `inputs.<input>.legacyPackages.<system>.<pkg>.version` ≥ `version` |
| `since` (`input`, `branch`, `since`) | the input's branch contains the fix (READY or UPDATE) | the lock follows `branch` and its `lastModified` ≥ `since` (the fix commit's committer time) |
| `ref` (`input`, `version`) | an input pinned to a tag; a release (or the pinned tag) has the fix | the lock's pinned tag ≥ `version` |

No `fixed` (no entry) while a fix isn't anywhere the lock could pick up, e.g.
"needs a backport": a date alone would lie there.

When a tag's check fails (API, nix), the previous entry for the same tag is
kept, so a network blip doesn't silence a warning.

Nix side, in the uptrail flake:
- `lib.evaluate { status, lock, pkgVersion }`: pure core, list of messages.
- `lib.warnings { self, system }`: reads `self + "/uptrail.status.json"`
  and `self + "/flake.lock"`; missing status file → no warnings.
- `nixosModules.default`, `homeManagerModules.default`: option
  `uptrail.flake` (set to the config's `self`); adds to `warnings`.

Message: `uptrail: <location>: <what>; the workaround can go (<note>)`.

Version comparison matches `version::at_least` (leading numeric parts,
optional `v`), so Rust and Nix agree.

The status file must be tracked by git for the flake to see it; after the
first `git add`, `--write` updates show up without committing.

## Left to the builder

Names of internals, test layout, README wording.
