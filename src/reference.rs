use std::fmt;

/// A GitHub issue or pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ref {
    pub owner: String,
    pub repo: String,
    pub number: u64,
}

impl Ref {
    /// Accepts `github:OWNER/REPO#N` and
    /// `https://github.com/OWNER/REPO/(pull|issues)/N`.
    pub fn parse(s: &str) -> Result<Ref, String> {
        let bad = || format!("bad reference `{s}` (want github:OWNER/REPO#NUMBER)");
        let (path, number) = if let Some(rest) = s.strip_prefix("github:") {
            rest.split_once('#').ok_or_else(bad)?
        } else if let Some(rest) = s.strip_prefix("https://github.com/") {
            let rest = rest.trim_end_matches('/');
            let (path, number) = rest.rsplit_once('/').ok_or_else(bad)?;
            let path = path
                .strip_suffix("/pull")
                .or_else(|| path.strip_suffix("/issues"))
                .ok_or_else(bad)?;
            (path, number)
        } else {
            return Err(bad());
        };
        let (owner, repo) = path.split_once('/').ok_or_else(bad)?;
        let valid = |p: &str| {
            !p.is_empty()
                && p.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
        };
        if !valid(owner) || !valid(repo) {
            return Err(bad());
        }
        let number = number.parse::<u64>().map_err(|_| bad())?;
        Ok(Ref {
            owner: owner.to_string(),
            repo: repo.to_string(),
            number,
        })
    }

    pub fn is_nixpkgs(&self) -> bool {
        self.owner.eq_ignore_ascii_case("NixOS") && self.repo.eq_ignore_ascii_case("nixpkgs")
    }
}

impl fmt::Display for Ref {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}#{}", self.owner, self.repo, self.number)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_short() {
        let r = Ref::parse("github:niri-wm/niri#4706").unwrap();
        assert_eq!(
            (r.owner.as_str(), r.repo.as_str(), r.number),
            ("niri-wm", "niri", 4706)
        );
        assert_eq!(r.to_string(), "niri-wm/niri#4706");
    }

    #[test]
    fn parses_url() {
        let r = Ref::parse("https://github.com/mawww/kakoune/issues/5593").unwrap();
        assert_eq!(
            (r.owner.as_str(), r.repo.as_str(), r.number),
            ("mawww", "kakoune", 5593)
        );
    }

    #[test]
    fn parses_pull_url() {
        let r = Ref::parse("https://github.com/a/b/pull/12").unwrap();
        assert_eq!(r.number, 12);
    }

    #[test]
    fn rejects() {
        for bad in [
            "github:foo#1",
            "gitlab:a/b#1",
            "github:a/b#x",
            "github:a/b",
            "github:/b#1",
            "github:a/b/c#1",
        ] {
            assert!(Ref::parse(bad).is_err(), "{bad} should be rejected");
        }
    }

    #[test]
    fn nixpkgs_detected() {
        assert!(Ref::parse("github:nixos/NixPkgs#1").unwrap().is_nixpkgs());
        assert!(!Ref::parse("github:niri-wm/niri#1").unwrap().is_nixpkgs());
    }
}
