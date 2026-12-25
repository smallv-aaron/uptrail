use anyhow::Context;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// The condition under which a tag's fix is in, checkable by Nix at
/// evaluation time without network (see nix/lib.nix).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Fixed {
    /// Nothing about the lock matters (until=closed/merged/released).
    Always { detail: String },
    /// `<input>.legacyPackages.<system>.<pkg>.version` is at least `version`.
    Pkg {
        input: String,
        pkg: String,
        version: String,
    },
    /// The input follows `branch` and was locked at or after `since` (Unix
    /// seconds: the fix commit's committer time). Only written once `branch`
    /// contains the fix.
    Since {
        input: String,
        branch: String,
        since: i64,
    },
    /// The input is pinned to a tag that is at least `version`.
    Ref { input: String, version: String },
}

pub const STATUS_FILE: &str = "uptrail.status.json";

/// One tag whose fix the lock may already have.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub location: String,
    #[serde(rename = "ref")]
    pub reference: String,
    pub note: Option<String>,
    pub fixed: Fixed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusFile {
    pub version: u32,
    pub waits: Vec<Entry>,
}

/// One checked tag, as `check` saw it.
pub struct Checked {
    pub location: String,
    pub reference: String,
    pub note: Option<String>,
    pub fixed: Option<Fixed>,
    /// The check failed, so `fixed` says nothing.
    pub error: bool,
}

/// The status file for this run. A tag whose check failed keeps its previous
/// entry (matched by reference and location, else by reference), so a
/// network failure doesn't silence a rebuild warning.
pub fn build(checked: &[Checked], previous: Option<&StatusFile>) -> StatusFile {
    let old = previous.map(|p| p.waits.as_slice()).unwrap_or_default();
    let waits = checked
        .iter()
        .filter_map(|c| {
            let fixed = if c.error {
                old.iter()
                    .find(|e| e.reference == c.reference && e.location == c.location)
                    .or_else(|| old.iter().find(|e| e.reference == c.reference))
                    .map(|e| e.fixed.clone())
            } else {
                c.fixed.clone()
            }?;
            Some(Entry {
                location: c.location.clone(),
                reference: c.reference.clone(),
                note: c.note.clone(),
                fixed,
            })
        })
        .collect();
    StatusFile { version: 1, waits }
}

pub fn render(f: &StatusFile) -> String {
    let mut s = serde_json::to_string_pretty(f).expect("status serializes");
    s.push('\n');
    s
}

pub fn load(root: &Path) -> anyhow::Result<Option<StatusFile>> {
    let path = root.join(STATUS_FILE);
    if !path.exists() {
        return Ok(None);
    }
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    // An unreadable old file only loses the fallback for failed checks.
    Ok(serde_json::from_str(&text).ok())
}

/// Writes the file if its content changed; true when it did.
pub fn write(root: &Path, f: &StatusFile) -> anyhow::Result<bool> {
    let path = root.join(STATUS_FILE);
    let text = render(f);
    if std::fs::read_to_string(&path).is_ok_and(|old| old == text) {
        return Ok(false);
    }
    // Write beside it, then rename: a half-written file would stop every
    // rebuild, since Nix can't recover from a JSON parse error.
    let tmp = root.join(format!(".{STATUS_FILE}.tmp"));
    std::fs::write(&tmp, text).with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, &path).with_context(|| format!("writing {}", path.display()))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checked(loc: &str, r: &str, fixed: Option<Fixed>, error: bool) -> Checked {
        Checked {
            location: loc.into(),
            reference: r.into(),
            note: None,
            fixed,
            error,
        }
    }

    fn merged() -> Fixed {
        Fixed::Always {
            detail: "merged".into(),
        }
    }

    fn entry(loc: &str, r: &str) -> Entry {
        Entry {
            location: loc.into(),
            reference: r.into(),
            note: None,
            fixed: merged(),
        }
    }

    #[test]
    fn keeps_fixed_drops_rest() {
        let f = build(
            &[
                checked("a.nix:1", "a/b#1", Some(merged()), false),
                checked("a.nix:2", "a/b#2", None, false),
            ],
            None,
        );
        assert_eq!(
            f,
            StatusFile {
                version: 1,
                waits: vec![entry("a.nix:1", "a/b#1")]
            }
        );
    }

    #[test]
    fn failed_check_keeps_previous_entry() {
        let old = StatusFile {
            version: 1,
            waits: vec![entry("a.nix:1", "a/b#1"), entry("b.nix:3", "c/d#2")],
        };
        // Same tag, moved to another line; and one that is now merely not fixed.
        let f = build(
            &[
                checked("a.nix:5", "a/b#1", None, true),
                checked("b.nix:3", "c/d#2", None, false),
            ],
            Some(&old),
        );
        assert_eq!(f.waits, vec![entry("a.nix:5", "a/b#1")]);
    }

    #[test]
    fn json_shape() {
        let f = StatusFile {
            version: 1,
            waits: vec![Entry {
                location: "n.nix:11".into(),
                reference: "niri-wm/niri#4706".into(),
                note: None,
                fixed: Fixed::Pkg {
                    input: "nixpkgs".into(),
                    pkg: "niri".into(),
                    version: "26.05".into(),
                },
            }],
        };
        let v: serde_json::Value = serde_json::from_str(&render(&f)).unwrap();
        assert_eq!(v["waits"][0]["ref"], "niri-wm/niri#4706");
        assert_eq!(v["waits"][0]["fixed"]["kind"], "pkg");
        assert_eq!(v["waits"][0]["fixed"]["version"], "26.05");
        assert!(render(&f).ends_with("}\n"));
    }

    #[test]
    fn write_reports_change_only() {
        let d = tempfile::tempdir().unwrap();
        let f = StatusFile {
            version: 1,
            waits: vec![entry("a.nix:1", "a/b#1")],
        };
        assert!(write(d.path(), &f).unwrap());
        assert!(!write(d.path(), &f).unwrap());
        let names: Vec<_> = std::fs::read_dir(d.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![std::ffi::OsString::from(STATUS_FILE)]);
        assert_eq!(load(d.path()).unwrap(), Some(f));
        assert_eq!(load(tempfile::tempdir().unwrap().path()).unwrap(), None);
    }
}
