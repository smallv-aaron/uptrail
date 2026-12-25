use crate::tag::{self, Location, Wait};
use anyhow::Context;
use serde::Deserialize;
use std::path::Path;

pub const LIST_FILE: &str = "uptrail.toml";

#[derive(Deserialize)]
struct List {
    #[serde(default)]
    wait: Vec<toml::Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    #[serde(rename = "ref")]
    reference: String,
    until: Option<String>,
    pkg: Option<String>,
    input: Option<String>,
    note: Option<String>,
}

/// Finds every tag under `root` (files sorted by path, then line), followed
/// by the entries of `root/uptrail.toml`.
pub fn scan(root: &Path) -> anyhow::Result<Vec<Wait>> {
    let mut files = Vec::new();
    for entry in ignore::WalkBuilder::new(root)
        .hidden(false)
        .require_git(false)
        .build()
    {
        let entry = entry?;
        if !entry.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        let path = entry.path();
        let rel = path.strip_prefix(root).unwrap_or(path).to_path_buf();
        if rel.components().any(|c| c.as_os_str() == ".git") {
            continue;
        }
        let name = rel.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name == "flake.lock"
            || name == LIST_FILE
            || name == crate::status::STATUS_FILE
            || name.ends_with(".md")
        {
            continue;
        }
        files.push(rel);
    }
    files.sort();

    let mut waits = Vec::new();
    for rel in files {
        // Binary and non-UTF-8 files can't hold a tag we could read.
        let Ok(text) = std::fs::read_to_string(root.join(&rel)) else {
            continue;
        };
        for (i, line) in text.lines().enumerate() {
            if let Some(spec) = tag::parse_line(line) {
                waits.push(Wait {
                    location: Location::File {
                        path: rel.clone(),
                        line: i + 1,
                    },
                    raw: line.trim().to_string(),
                    spec,
                });
            }
        }
    }

    let list_path = root.join(LIST_FILE);
    if list_path.exists() {
        let text = std::fs::read_to_string(&list_path)
            .with_context(|| format!("reading {}", list_path.display()))?;
        let list: List =
            toml::from_str(&text).with_context(|| format!("parsing {}", list_path.display()))?;
        // Header lines, in order; the toml crate doesn't give positions.
        let headers: Vec<usize> = text
            .lines()
            .enumerate()
            .filter(|(_, l)| {
                l.split('#').next().unwrap_or("").replace([' ', '\t'], "") == "[[wait]]"
            })
            .map(|(i, _)| i + 1)
            .collect();
        let have_lines = headers.len() == list.wait.len();
        // Each entry is checked on its own, so one bad entry doesn't hide the rest.
        for (i, value) in list.wait.into_iter().enumerate() {
            let raw = value
                .get("ref")
                .and_then(|r| r.as_str())
                .unwrap_or("")
                .to_string();
            let spec = value
                .try_into::<Entry>()
                .map_err(|e| e.to_string())
                .and_then(|e| {
                    tag::build(
                        &e.reference,
                        e.until.as_deref(),
                        e.pkg.as_deref(),
                        e.input.as_deref(),
                        e.note,
                    )
                });
            waits.push(Wait {
                location: Location::List {
                    line: have_lines.then(|| headers[i]),
                },
                raw,
                spec,
            });
        }
    }
    Ok(waits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write(dir: &Path, rel: &str, body: &str) {
        let p = dir.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, body).unwrap();
    }

    #[test]
    fn finds_tags_with_lines() {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), "b.nix", "x\n# uptrail: github:a/b#2\n");
        write(d.path(), "a/c.kdl", "// uptrail: github:a/b#1\n");
        let w = scan(d.path()).unwrap();
        let locs: Vec<String> = w.iter().map(|w| w.location.to_string()).collect();
        assert_eq!(locs, vec!["a/c.kdl:1", "b.nix:2"]);
        assert!(w.iter().all(|w| w.spec.is_ok()));
    }

    #[test]
    fn skips_markdown_and_lock() {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), "README.md", "# uptrail: github:a/b#1\n");
        write(d.path(), "flake.lock", "uptrail: github:a/b#1\n");
        write(d.path(), "uptrail.status.json", "uptrail: github:a/b#1\n");
        assert!(scan(d.path()).unwrap().is_empty());
    }

    #[test]
    fn reads_list() {
        let d = tempfile::tempdir().unwrap();
        write(
            d.path(),
            "uptrail.toml",
            "[[wait]]\nref = \"github:a/b#1\"\nuntil = \"released\"\nnote = \"hi\"\n\n[[wait]]\nref = \"github:NixOS/nixpkgs#9\"\n",
        );
        let w = scan(d.path()).unwrap();
        assert_eq!(w.len(), 2);
        assert_eq!(w[0].location.to_string(), "uptrail.toml:1");
        assert_eq!(w[1].location.to_string(), "uptrail.toml:6");
        assert_eq!(w[0].spec.as_ref().unwrap().note.as_deref(), Some("hi"));
    }

    #[test]
    fn list_lines_skip_comments() {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), "uptrail.toml", "# waits\n\n[[wait]]\nref = \"github:a/b#1\"\n  [[ wait ]]  # second\nref = \"github:a/b#2\"\n");
        let locs: Vec<String> = scan(d.path())
            .unwrap()
            .iter()
            .map(|w| w.location.to_string())
            .collect();
        assert_eq!(locs, vec!["uptrail.toml:3", "uptrail.toml:5"]);
    }

    #[test]
    fn inline_list_has_no_line() {
        let d = tempfile::tempdir().unwrap();
        write(
            d.path(),
            "uptrail.toml",
            "wait = [{ ref = \"github:a/b#1\" }]\n",
        );
        let w = scan(d.path()).unwrap();
        assert_eq!(w[0].location.to_string(), "uptrail.toml");
    }

    #[test]
    fn bad_list_entry_is_invalid_not_fatal() {
        let d = tempfile::tempdir().unwrap();
        write(
            d.path(),
            "uptrail.toml",
            "[[wait]]\nref = \"nope\"\n\n[[wait]]\nref = \"github:a/b#1\"\n",
        );
        let w = scan(d.path()).unwrap();
        assert!(w[0].spec.is_err());
        assert!(w[1].spec.is_ok());
    }

    #[test]
    fn unknown_list_key_is_invalid_not_fatal() {
        let d = tempfile::tempdir().unwrap();
        write(
            d.path(),
            "uptrail.toml",
            "[[wait]]\nref = \"github:a/b#1\"\nwhen = \"x\"\n\n[[wait]]\nref = \"github:a/b#2\"\n",
        );
        let w = scan(d.path()).unwrap();
        assert!(w[0].spec.as_ref().unwrap_err().contains("when"));
        assert!(w[1].spec.is_ok());
    }

    #[test]
    fn respects_ignore_files() {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), ".ignore", "skip/\n");
        write(d.path(), "skip/x.nix", "# uptrail: github:a/b#1\n");
        assert!(scan(d.path()).unwrap().is_empty());
    }

    #[test]
    fn respects_gitignore_outside_git() {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), ".gitignore", "junk/\n");
        write(d.path(), "junk/x.nix", "# uptrail: github:a/b#1\n");
        assert!(scan(d.path()).unwrap().is_empty());
    }

    #[test]
    fn skips_binary_files() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("x.bin"), [0xff, 0xfe, b'u', 0x00]).unwrap();
        assert!(scan(d.path()).unwrap().is_empty());
    }
}
