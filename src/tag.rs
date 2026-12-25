use crate::reference::Ref;
use std::fmt;
use std::path::PathBuf;

/// What has to happen before a workaround can go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Until {
    Closed,
    Merged,
    Released,
    Nixpkgs,
    Input,
}

impl Until {
    pub fn parse(s: &str) -> Result<Until, String> {
        match s {
            "closed" => Ok(Until::Closed),
            "merged" => Ok(Until::Merged),
            "released" => Ok(Until::Released),
            "nixpkgs" => Ok(Until::Nixpkgs),
            "input" => Ok(Until::Input),
            _ => Err(format!(
                "unknown until={s} (use closed, merged, released, nixpkgs or input)"
            )),
        }
    }
}

impl fmt::Display for Until {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Until::Closed => "closed",
            Until::Merged => "merged",
            Until::Released => "released",
            Until::Nixpkgs => "nixpkgs",
            Until::Input => "input",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitSpec {
    pub reference: Ref,
    pub until: Until,
    pub pkg: Option<String>,
    pub input: String,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Location {
    File {
        path: PathBuf,
        line: usize,
    },
    /// An entry in uptrail.toml, at the line of its `[[wait]]` header
    /// (unknown for the inline `wait = [...]` form).
    List {
        line: Option<usize>,
    },
}

impl fmt::Display for Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Location::File { path, line } => write!(f, "{}:{}", path.display(), line),
            Location::List { line: Some(line) } => write!(f, "uptrail.toml:{line}"),
            Location::List { line: None } => f.write_str("uptrail.toml"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Wait {
    pub location: Location,
    pub raw: String,
    pub spec: Result<WaitSpec, String>,
}

/// Builds a spec from its parts, applying defaults and validation.
pub fn build(
    reference: &str,
    until: Option<&str>,
    pkg: Option<&str>,
    input: Option<&str>,
    note: Option<String>,
) -> Result<WaitSpec, String> {
    let reference = Ref::parse(reference)?;
    let until = match until {
        Some(u) => Until::parse(u)?,
        None if reference.is_nixpkgs() => Until::Nixpkgs,
        None => Until::Merged,
    };
    // pkg and input end up inside a `nix eval` expression, so only plain
    // attribute names are allowed.
    let check = |key: &str, v: &str| {
        let ok = !v.is_empty()
            && v.chars()
                .all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c));
        if ok {
            Ok(())
        } else {
            Err(format!("bad {key}={v} (letters, digits, _ . - only)"))
        }
    };
    if let Some(p) = pkg {
        check("pkg", p)?;
    }
    let input = input.unwrap_or("nixpkgs");
    check("input", input)?;
    if until == Until::Nixpkgs && !reference.is_nixpkgs() && pkg.is_none() {
        return Err("until=nixpkgs needs pkg= for repos other than NixOS/nixpkgs".into());
    }
    Ok(WaitSpec {
        reference,
        until,
        pkg: pkg.map(str::to_string),
        input: input.to_string(),
        note,
    })
}

/// Finds an `uptrail:` tag in a line. `None` when the line has none.
pub fn parse_line(line: &str) -> Option<Result<WaitSpec, String>> {
    // A tag is the word `uptrail:` followed by whitespace (or the line end);
    // prose such as "the `uptrail:` tags" or "myuptrail:" is not one.
    let rest = line.match_indices("uptrail:").find_map(|(i, m)| {
        let before = line[..i].chars().next_back();
        let rest = &line[i + m.len()..];
        let word_start = !before.is_some_and(|c| c.is_alphanumeric() || "_-`".contains(c));
        let followed = rest.is_empty() || rest.starts_with(char::is_whitespace);
        (word_start && followed).then_some(rest)
    })?;
    let mut tokens = rest.split_whitespace();
    let Some(reference) = tokens.next() else {
        return Some(Err("uptrail: tag without a reference".into()));
    };
    let (mut until, mut pkg, mut input) = (None, None, None);
    for token in tokens {
        // The first plain word ends the tag, so trailing `*/` or prose is fine.
        let Some((key, value)) = token.split_once('=') else {
            break;
        };
        let slot = match key {
            "until" => &mut until,
            "pkg" => &mut pkg,
            "input" => &mut input,
            _ => return Some(Err(format!("unknown key {key}= (use until, pkg or input)"))),
        };
        *slot = Some(value);
    }
    Some(build(reference, until, pkg, input, None))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(line: &str) -> WaitSpec {
        parse_line(line).expect("tag found").expect("valid tag")
    }

    fn err(line: &str) -> String {
        parse_line(line)
            .expect("tag found")
            .expect_err("invalid tag")
    }

    #[test]
    fn defaults_nixpkgs() {
        let s = ok("# uptrail: github:NixOS/nixpkgs#603364");
        assert_eq!(s.until, Until::Nixpkgs);
        assert_eq!(s.input, "nixpkgs");
        assert_eq!(s.reference.number, 603364);
    }

    #[test]
    fn defaults_merged() {
        assert_eq!(ok("# uptrail: github:a/b#1").until, Until::Merged);
    }

    #[test]
    fn reads_keys() {
        let s = ok("    // uptrail: github:niri-wm/niri#4706 until=nixpkgs pkg=niri input=nixpkgs-unstable");
        assert_eq!(s.until, Until::Nixpkgs);
        assert_eq!(s.pkg.as_deref(), Some("niri"));
        assert_eq!(s.input, "nixpkgs-unstable");
    }

    #[test]
    fn stops_at_plain_token() {
        let s = ok("/* uptrail: github:a/b#1 until=released */");
        assert_eq!(s.until, Until::Released);
    }

    #[test]
    fn unknown_key_errors() {
        assert!(err("# uptrail: github:a/b#1 when=merged").contains("when"));
    }

    #[test]
    fn bad_until_errors() {
        assert!(err("# uptrail: github:a/b#1 until=soon").contains("until=soon"));
    }

    #[test]
    fn bad_reference_errors() {
        assert!(err("# uptrail: a/b#1").contains("bad reference"));
    }

    #[test]
    fn nixpkgs_needs_pkg() {
        assert!(err("# uptrail: github:a/b#1 until=nixpkgs").contains("needs pkg="));
    }

    #[test]
    fn rejects_injection() {
        assert!(
            parse_line("# uptrail: github:a/b#1 until=nixpkgs pkg=niri\"};")
                .unwrap()
                .is_err()
        );
        assert!(parse_line("# uptrail: github:a/b#1 until=input input=${x}")
            .unwrap()
            .is_err());
    }

    #[test]
    fn prose_mentions_are_not_tags() {
        assert!(parse_line("# It reads the `uptrail:` tags and uptrail.toml").is_none());
        assert!(parse_line("# see myuptrail: github:a/b#1").is_none());
        assert!(parse_line("# uptrail:github:a/b#1").is_none());
    }

    #[test]
    fn bare_tag_at_line_end_is_invalid() {
        assert!(parse_line("# uptrail:").unwrap().is_err());
    }

    #[test]
    fn no_tag_is_none() {
        assert!(parse_line("# remove once upstream fixes it").is_none());
    }
}
