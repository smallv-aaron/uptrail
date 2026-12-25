use anyhow::{bail, Context};
use std::path::PathBuf;
use std::process::Command;

pub trait PkgVersions {
    /// `<pkg>.version` from the flake input `input` as locked.
    fn version(&self, input: &str, pkg: &str) -> anyhow::Result<String>;
}

/// Asks `nix eval` about the flake at `root`.
pub struct NixEval {
    pub root: PathBuf,
}

impl PkgVersions for NixEval {
    fn version(&self, input: &str, pkg: &str) -> anyhow::Result<String> {
        let root = self
            .root
            .canonicalize()
            .context("finding the flake directory")?;
        let root = root.to_str().context("flake path is not UTF-8")?;
        // input and pkg were checked to be plain attribute names; the path
        // must not break out of the string either.
        if root.contains(['"', '\\', '$']) {
            bail!("can't evaluate a flake whose path contains \", \\ or $");
        }
        let expr = format!(
            "(builtins.getFlake \"path:{root}\").inputs.{input}.legacyPackages.${{builtins.currentSystem}}.{pkg}.version"
        );
        let out = Command::new("nix")
            .args([
                "eval",
                "--raw",
                "--impure",
                "--extra-experimental-features",
                "nix-command flakes",
                "--expr",
                &expr,
            ])
            .output()
            .context("running nix eval")?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            let last = err
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("")
                .trim();
            bail!("nix eval of {input}.{pkg}.version failed: {last}");
        }
        Ok(String::from_utf8(out.stdout)
            .context("nix eval output")?
            .trim()
            .to_string())
    }
}
