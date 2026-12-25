# Contributing to uptrail

Thanks for wanting to help. Bug reports, ideas and pull requests are all
welcome.

## Before you write code

For anything bigger than a bug fix, please **open an issue first** and sketch
what you have in mind. Examples are a new kind of source (nvfetcher, other
forges), a new tag field, or a change to `uptrail.status.json`. Agreeing on
the shape first saves both of us a rewrite.

Small fixes (typos, a clearer message, an obvious bug) can go straight to a
pull request.

## Setup

You need Nix with flakes. Everything else comes from the dev shell:

```
nix develop
cargo test
```

## Before you open a pull request

- `cargo fmt`. `nix flake check` fails on unformatted code.
- `cargo clippy --all-targets -- -D warnings` is clean.
- `cargo test` passes.
- `nix flake check` passes. It builds the package, checks the formatting and
  runs the Nix library tests in `nix/tests.nix`.

## Tests

- New behaviour comes with a test, and a bug fix with a test that failed
  before the fix.
- Tests never touch the network. GitHub goes through the `GitHub` trait in
  `src/github.rs`, and the resolver tests use a fake (`FakeGitHub` in
  `src/resolve.rs`). CLI tests in `tests/cli.rs` run with `--offline`.
- The rebuild-warning logic lives in Nix (`nix/lib.nix`) and mirrors parts
  of the Rust code (version comparison, for example). If you change one,
  change the other and add a case to `nix/tests.nix`.

## Guidelines

- uptrail only reports. It never edits the user's files.
- A rebuild must never break because of uptrail. Anything in `nix/lib.nix`
  that can throw stays inside `builtins.tryEval`.
- Keep messages short and say what the user can do next.

## License

By contributing, you agree that your contributions are licensed under the
MIT license (see `LICENSE`).
