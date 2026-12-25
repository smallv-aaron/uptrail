use anyhow::Context;
use serde_json::Value;
use std::path::Path;

/// One flake input as `flake.lock` pins it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputInfo {
    pub kind: String,
    pub owner: Option<String>,
    pub repo: Option<String>,
    pub rev: Option<String>,
    /// The branch or tag the input follows (`original.ref`).
    pub reference: Option<String>,
}

impl InputInfo {
    /// True when `reference` names a branch that moves, false for tags
    /// (`v1.3.2`, `26.05`) or no ref at all.
    pub fn is_branch(&self) -> bool {
        let Some(r) = self.reference.as_deref() else {
            return false;
        };
        let mut chars = r.chars();
        let tag_like = match chars.next() {
            Some('v' | 'V') => chars.next().is_some_and(|c| c.is_ascii_digit()),
            _ => r.chars().all(|c| c.is_ascii_digit() || c == '.'),
        };
        !tag_like
    }
}

pub struct FlakeLock {
    nodes: Value,
}

impl FlakeLock {
    pub fn load(root: &Path) -> anyhow::Result<Option<FlakeLock>> {
        let path = root.join("flake.lock");
        if !path.exists() {
            return Ok(None);
        }
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        Self::parse(&text).map(Some)
    }

    pub fn parse(text: &str) -> anyhow::Result<FlakeLock> {
        let v: Value = serde_json::from_str(text).context("parsing flake.lock")?;
        Ok(FlakeLock {
            nodes: v["nodes"].clone(),
        })
    }

    pub fn input(&self, name: &str) -> Option<InputInfo> {
        let node_name = self.resolve(&self.nodes["root"]["inputs"][name], 0)?;
        let node = &self.nodes[node_name.as_str()];
        let field = |section: &str, key: &str| node[section][key].as_str().map(str::to_string);
        Some(InputInfo {
            kind: field("locked", "type")?,
            owner: field("locked", "owner"),
            repo: field("locked", "repo"),
            rev: field("locked", "rev"),
            reference: field("original", "ref"),
        })
    }

    /// An input points at a node by name, or (with `follows`) by a path of
    /// input names starting at the root.
    fn resolve(&self, target: &Value, depth: usize) -> Option<String> {
        if depth > 32 {
            return None;
        }
        match target {
            Value::String(s) => Some(s.clone()),
            Value::Array(path) => {
                let mut node = "root".to_string();
                for seg in path {
                    let next = &self.nodes[node.as_str()]["inputs"][seg.as_str()?];
                    node = self.resolve(next, depth + 1)?;
                }
                Some(node)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCK: &str = r#"{
      "nodes": {
        "home-manager": {
          "inputs": { "nixpkgs": ["nixpkgs"] },
          "locked": { "type": "github", "owner": "nix-community", "repo": "home-manager", "rev": "hm" },
          "original": { "type": "github", "owner": "nix-community", "repo": "home-manager" }
        },
        "nixpkgs_2": {
          "locked": { "type": "github", "owner": "NixOS", "repo": "nixpkgs", "rev": "d33083e70a19" },
          "original": { "type": "github", "owner": "NixOS", "repo": "nixpkgs", "ref": "nixos-26.11" }
        },
        "voxtype": {
          "locked": { "type": "github", "owner": "peteonrails", "repo": "voxtype", "rev": "7e85" },
          "original": { "type": "github", "owner": "peteonrails", "repo": "voxtype", "ref": "v1.3.2" }
        },
        "root": {
          "inputs": {
            "home-manager": "home-manager",
            "nixpkgs": "nixpkgs_2",
            "voxtype": "voxtype",
            "hm-nixpkgs": ["home-manager", "nixpkgs"]
          }
        }
      },
      "root": "root",
      "version": 7
    }"#;

    #[test]
    fn resolves_renamed_node() {
        let i = FlakeLock::parse(LOCK).unwrap().input("nixpkgs").unwrap();
        assert_eq!(i.kind, "github");
        assert_eq!(i.owner.as_deref(), Some("NixOS"));
        assert_eq!(i.rev.as_deref(), Some("d33083e70a19"));
        assert_eq!(i.reference.as_deref(), Some("nixos-26.11"));
    }

    #[test]
    fn resolves_follows() {
        let i = FlakeLock::parse(LOCK).unwrap().input("hm-nixpkgs").unwrap();
        assert_eq!(i.rev.as_deref(), Some("d33083e70a19"));
    }

    #[test]
    fn missing_input_none() {
        assert!(FlakeLock::parse(LOCK).unwrap().input("nope").is_none());
    }

    #[test]
    fn tag_ref_is_not_branch() {
        let l = FlakeLock::parse(LOCK).unwrap();
        assert!(!l.input("voxtype").unwrap().is_branch());
        assert!(l.input("nixpkgs").unwrap().is_branch());
        assert!(!l.input("home-manager").unwrap().is_branch());
    }

    #[test]
    fn load_absent_is_none() {
        let d = tempfile::tempdir().unwrap();
        assert!(FlakeLock::load(d.path()).unwrap().is_none());
        std::fs::write(d.path().join("flake.lock"), LOCK).unwrap();
        assert!(FlakeLock::load(d.path()).unwrap().is_some());
    }
}
