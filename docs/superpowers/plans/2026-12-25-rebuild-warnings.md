# Rebuild warnings Implementation Plan

**Goal:** warnings at `nixos-rebuild` when a tagged fix has reached the lock.
**Spec:** docs/superpowers/specs/2026-12-25-rebuild-warnings-design.md

1. `GitHub::commit_time(owner, repo, sha) -> i64` (unix seconds, permanent
   cache, `/repos/{o}/{r}/commits/{sha}` → `commit.committer.date`), with an
   RFC 3339 parser test.
2. `status.rs`: `Fixed` enum (serde `kind` tag), `Entry`, `StatusFile`;
   `Outcome.fixed` filled by `resolve` per the spec table; tests per kind,
   and none for "needs a backport".
3. `check --write`: render, keep previous entries for errored tags, write
   only on change; scanner skips `uptrail.status.json`; CLI test.
4. Nix: `nix/lib.nix` (`evaluate`, `warnings`, version compare matching
   Rust), modules, `checks` with `lib.runTests` cases per kind; flake outputs.
5. README section; `cargo test`, clippy, `nix flake check`.
