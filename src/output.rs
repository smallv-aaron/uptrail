use crate::resolve::Status;
use serde::{Serialize, Serializer};

impl Serialize for Status {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Row {
    pub location: String,
    pub reference: String,
    pub until: String,
    /// `None` in `list`, which doesn't ask GitHub.
    pub status: Option<Status>,
    pub detail: String,
    pub error: bool,
    pub note: Option<String>,
}

/// One aligned line per row: STATUS LOCATION REF DETAIL[ — note].
pub fn text(rows: &[Row]) -> String {
    let loc_w = rows
        .iter()
        .map(|r| r.location.chars().count())
        .max()
        .unwrap_or(0);
    let ref_w = rows
        .iter()
        .map(|r| r.reference.chars().count())
        .max()
        .unwrap_or(0);
    let mut out = String::new();
    for r in rows {
        let status = r.status.map(|s| s.to_string()).unwrap_or_default();
        let mut line = format!(
            "{status:<8} {:<loc_w$}  {:<ref_w$}  {}",
            r.location, r.reference, r.detail
        );
        if let Some(note) = &r.note {
            line.push_str(" — ");
            line.push_str(note);
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

pub fn json(rows: &[Row]) -> String {
    serde_json::to_string_pretty(rows).expect("rows serialize")
}

/// 0: nothing to do. 1: something is READY or needs an UPDATE. 2: errors.
pub fn exit_code(rows: &[Row]) -> i32 {
    if rows.iter().any(|r| r.error) {
        2
    } else if rows
        .iter()
        .any(|r| matches!(r.status, Some(Status::Ready | Status::Update)))
    {
        1
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(status: Status, error: bool) -> Row {
        Row {
            location: "a.nix:1".into(),
            reference: "a/b#1".into(),
            until: "merged".into(),
            status: Some(status),
            detail: "d".into(),
            error,
            note: None,
        }
    }

    #[test]
    fn exit_codes() {
        assert_eq!(
            exit_code(&[row(Status::Open, false), row(Status::Merged, false)]),
            0
        );
        assert_eq!(
            exit_code(&[row(Status::Open, false), row(Status::Ready, false)]),
            1
        );
        assert_eq!(exit_code(&[row(Status::Update, false)]), 1);
        assert_eq!(
            exit_code(&[row(Status::Ready, false), row(Status::Invalid, true)]),
            2
        );
        assert_eq!(exit_code(&[row(Status::Unknown, false)]), 0);
        assert_eq!(exit_code(&[row(Status::Unknown, true)]), 2);
        assert_eq!(exit_code(&[]), 0);
    }

    #[test]
    fn text_aligns() {
        let mut a = row(Status::Ready, false);
        a.location = "nix/desktop/niri.nix:8".into();
        a.reference = "niri-wm/niri#4706".into();
        let mut b = row(Status::Open, false);
        b.note = Some("Instagram login".into());
        let t = text(&[a, b]);
        let lines: Vec<&str> = t.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with("READY    nix/desktop/niri.nix:8"));
        assert!(lines[1].starts_with("OPEN     a.nix:1"));
        assert_eq!(lines[0].find("niri-wm"), lines[1].find("a/b#1"));
        assert!(lines[1].ends_with("d — Instagram login"));
    }

    #[test]
    fn json_has_fields() {
        let v: serde_json::Value =
            serde_json::from_str(&json(&[row(Status::Update, false)])).unwrap();
        assert_eq!(v[0]["status"], "UPDATE");
        assert_eq!(v[0]["reference"], "a/b#1");
        assert_eq!(v[0]["location"], "a.nix:1");
        assert_eq!(v[0]["until"], "merged");
        assert_eq!(v[0]["error"], false);
    }
}
