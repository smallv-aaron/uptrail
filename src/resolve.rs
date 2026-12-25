use crate::github::{GitHub, Item, Release};
use crate::lock::FlakeLock;
use crate::nixeval::PkgVersions;
use crate::status::Fixed;
use crate::tag::{Until, WaitSpec};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Open,
    Merged,
    Released,
    Update,
    Ready,
    Unknown,
    Invalid,
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Status::Open => "OPEN",
            Status::Merged => "MERGED",
            Status::Released => "RELEASED",
            Status::Update => "UPDATE",
            Status::Ready => "READY",
            Status::Unknown => "UNKNOWN",
            Status::Invalid => "INVALID",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub status: Status,
    pub detail: String,
    /// True when the status comes from a failure (API, nix), not a decision.
    pub error: bool,
    /// When the fix counts as in, for rebuild-time checks (`check --write`).
    pub fixed: Option<Fixed>,
}

pub fn resolve(
    spec: &WaitSpec,
    gh: &dyn GitHub,
    lock: Option<&FlakeLock>,
    nix: &dyn PkgVersions,
) -> Outcome {
    decide(spec, gh, lock, nix).unwrap_or_else(|e| Outcome {
        status: Status::Unknown,
        detail: format!("{e:#}"),
        error: true,
        fixed: None,
    })
}

fn out(status: Status, detail: impl Into<String>) -> anyhow::Result<Outcome> {
    Ok(Outcome {
        status,
        detail: detail.into(),
        error: false,
        fixed: None,
    })
}

fn out_fixed(
    status: Status,
    detail: impl Into<String>,
    fixed: Option<Fixed>,
) -> anyhow::Result<Outcome> {
    Ok(Outcome {
        status,
        detail: detail.into(),
        error: false,
        fixed,
    })
}

fn always(detail: &str) -> Option<Fixed> {
    Some(Fixed::Always {
        detail: detail.into(),
    })
}

/// `v26.05` → `26.05`, as Nix's comparison in nix/lib.nix expects.
fn bare(tag: &str) -> String {
    tag.strip_prefix(['v', 'V']).unwrap_or(tag).to_string()
}

fn decide(
    spec: &WaitSpec,
    gh: &dyn GitHub,
    lock: Option<&FlakeLock>,
    nix: &dyn PkgVersions,
) -> anyhow::Result<Outcome> {
    let r = &spec.reference;
    let item = gh.item(r)?;
    if item.open {
        return out(Status::Open, "open");
    }
    if item.is_pr && !item.merged {
        return out(Status::Unknown, "closed without merging");
    }
    if spec.until == Until::Closed {
        let d = if item.merged { "merged" } else { "closed" };
        return out_fixed(Status::Ready, d, always(d));
    }
    let Some(commit) = item.fix_commit.as_deref() else {
        return out(
            Status::Unknown,
            "closed without a linked commit; tag the PR instead",
        );
    };
    match spec.until {
        Until::Closed => unreachable!("handled above"),
        Until::Merged => out_fixed(Status::Ready, "merged", always("merged")),
        Until::Released => match first_release(gh, r, commit, &item)? {
            Some(tag) => {
                let d = format!("in {tag}");
                out_fixed(Status::Ready, &d, always(&d))
            }
            None => out(Status::Merged, "not in a release yet"),
        },
        Until::Input => in_input(spec, gh, lock, commit, &item),
        Until::Nixpkgs if r.is_nixpkgs() => in_input(spec, gh, lock, commit, &item),
        Until::Nixpkgs => {
            let Some(tag) = first_release(gh, r, commit, &item)? else {
                return out(Status::Merged, "not in a release yet");
            };
            let pkg = spec.pkg.as_deref().unwrap_or_default();
            let fixed = Some(Fixed::Pkg {
                input: spec.input.clone(),
                pkg: pkg.into(),
                version: bare(&tag),
            });
            let have = nix.version(&spec.input, pkg)?;
            match crate::version::at_least(&have, &tag) {
                Some(true) => out_fixed(
                    Status::Ready,
                    format!("released in {tag}; nixpkgs has {have}"),
                    fixed,
                ),
                Some(false) => out_fixed(
                    Status::Released,
                    format!("released in {tag}; your nixpkgs has {have}"),
                    fixed,
                ),
                None => out(Status::Unknown, format!("can't compare {have} with {tag}")),
            }
        }
    }
}

/// The oldest release that contains `commit`, among those published after
/// the fix (all of them when dates are unknown, as with plain tags).
fn first_release(
    gh: &dyn GitHub,
    r: &crate::reference::Ref,
    commit: &str,
    item: &Item,
) -> anyhow::Result<Option<String>> {
    let releases: Vec<Release> = gh.releases(&r.owner, &r.repo)?;
    let after_fix = |rel: &Release| match (&rel.published_at, &item.closed_at) {
        (Some(p), Some(c)) => p >= c, // RFC 3339 UTC strings sort by time
        _ => true,
    };
    for rel in releases.iter().rev().filter(|rel| after_fix(rel)) {
        if gh.contains(&r.owner, &r.repo, commit, &rel.tag)? {
            return Ok(Some(rel.tag.clone()));
        }
    }
    Ok(None)
}

/// Has the fix reached the flake input `spec.input` as locked?
fn in_input(
    spec: &WaitSpec,
    gh: &dyn GitHub,
    lock: Option<&FlakeLock>,
    commit: &str,
    item: &Item,
) -> anyhow::Result<Outcome> {
    let r = &spec.reference;
    let name = &spec.input;
    let lock = lock
        .ok_or_else(|| anyhow::anyhow!("no flake.lock in this folder; can't check input {name}"))?;
    let info = lock
        .input(name)
        .ok_or_else(|| anyhow::anyhow!("no input {name} in flake.lock"))?;
    let same =
        |a: &Option<String>, b: &str| a.as_deref().is_some_and(|a| a.eq_ignore_ascii_case(b));
    if info.kind != "github" || !same(&info.owner, &r.owner) || !same(&info.repo, &r.repo) {
        anyhow::bail!("input {name} is not {}/{}", r.owner, r.repo);
    }
    let rev = info
        .rev
        .as_deref()
        .ok_or_else(|| anyhow::anyhow!("input {name} has no locked rev"))?;
    let branch = info.reference.as_deref().filter(|_| info.is_branch());
    let pinned_tag = info.reference.as_deref().filter(|_| !info.is_branch());
    let since = |b: &str| -> anyhow::Result<Option<Fixed>> {
        let since = gh.commit_time(&r.owner, &r.repo, commit)?;
        Ok(Some(Fixed::Since {
            input: name.clone(),
            branch: b.into(),
            since,
        }))
    };
    if gh.contains(&r.owner, &r.repo, commit, rev)? {
        let short = &rev[..rev.len().min(8)];
        let fixed = match (branch, pinned_tag) {
            (Some(b), _) => since(b)?,
            (None, Some(t)) => Some(Fixed::Ref {
                input: name.clone(),
                version: bare(t),
            }),
            (None, None) => always(&format!("in your locked {name}")),
        };
        return out_fixed(
            Status::Ready,
            format!("in your locked {name} ({short})"),
            fixed,
        );
    }
    if let Some(b) = branch {
        if gh.contains(&r.owner, &r.repo, commit, b)? {
            return out_fixed(
                Status::Update,
                format!("in {b}, not your lock; run nix flake update"),
                since(b)?,
            );
        }
    }
    if r.is_nixpkgs() {
        let base = item.base.as_deref().unwrap_or("");
        let dev_branch = base == "master" || base.starts_with("staging");
        // Only numbered release branches (nixos-26.11, release-26.11) need a
        // backport; master changes reach nixos-unstable on their own.
        let release_branch = |b: &&str| {
            ["nixos-", "release-"].iter().any(|p| {
                b.strip_prefix(p)
                    .is_some_and(|v| v.starts_with(|c: char| c.is_ascii_digit()))
            })
        };
        if let Some(b) = branch.filter(release_branch) {
            if dev_branch {
                return out(
                    Status::Merged,
                    format!(
                        "merged into {base}; {b} needs a backport (or use input=nixpkgs-unstable)"
                    ),
                );
            }
        }
        return out(
            Status::Merged,
            format!("not in {} yet", branch.unwrap_or(name)),
        );
    }
    match first_release(gh, r, commit, item)? {
        Some(tag) => {
            let fixed = pinned_tag.map(|_| Fixed::Ref {
                input: name.clone(),
                version: bare(&tag),
            });
            out_fixed(
                Status::Released,
                format!("in {tag}, not in your lock"),
                fixed,
            )
        }
        None => out(Status::Merged, "not in a release yet"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reference::Ref;
    use crate::tag;
    use anyhow::anyhow;
    use std::collections::{HashMap, HashSet};

    #[derive(Default)]
    struct FakeGitHub {
        items: HashMap<u64, Item>,
        contains: HashSet<(String, String)>,
        releases: Vec<Release>,
        fail: bool,
    }

    impl GitHub for FakeGitHub {
        fn item(&self, r: &Ref) -> anyhow::Result<Item> {
            if self.fail {
                return Err(anyhow!("can't reach GitHub: offline"));
            }
            self.items
                .get(&r.number)
                .cloned()
                .ok_or_else(|| anyhow!("no such item"))
        }
        fn contains(&self, _: &str, _: &str, commit: &str, rev: &str) -> anyhow::Result<bool> {
            Ok(self
                .contains
                .contains(&(commit.to_string(), rev.to_string())))
        }
        fn releases(&self, _: &str, _: &str) -> anyhow::Result<Vec<Release>> {
            Ok(self.releases.clone())
        }
        fn commit_time(&self, _: &str, _: &str, sha: &str) -> anyhow::Result<i64> {
            Ok(if sha == "C" { 1_797_789_851 } else { 0 })
        }
    }

    struct FakeNix(Option<&'static str>);

    impl PkgVersions for FakeNix {
        fn version(&self, _: &str, _: &str) -> anyhow::Result<String> {
            self.0
                .map(str::to_string)
                .ok_or_else(|| anyhow!("attribute missing"))
        }
    }

    const LOCK: &str = r#"{"nodes":{
      "nixpkgs_2":{"locked":{"type":"github","owner":"NixOS","repo":"nixpkgs","rev":"LOCKREV"},
                   "original":{"type":"github","owner":"NixOS","repo":"nixpkgs","ref":"nixos-26.11"}},
      "nixpkgs-unstable":{"locked":{"type":"github","owner":"NixOS","repo":"nixpkgs","rev":"UNSTREV"},
                   "original":{"type":"github","owner":"NixOS","repo":"nixpkgs","ref":"nixos-unstable"}},
      "voxtype":{"locked":{"type":"github","owner":"peteonrails","repo":"voxtype","rev":"VOXREV"},
                 "original":{"type":"github","owner":"peteonrails","repo":"voxtype","ref":"v1.3.2"}},
      "root":{"inputs":{"nixpkgs":"nixpkgs_2","nixpkgs-unstable":"nixpkgs-unstable","voxtype":"voxtype"}}}}"#;

    fn spec(line: &str) -> WaitSpec {
        tag::parse_line(line).unwrap().unwrap()
    }

    fn merged_pr(commit: &str, base: &str) -> Item {
        Item {
            is_pr: true,
            merged: true,
            fix_commit: Some(commit.into()),
            closed_at: Some("2026-06-01T00:00:00Z".into()),
            base: Some(base.into()),
            ..Item::default()
        }
    }

    fn rel(tag: &str, at: &str) -> Release {
        Release {
            tag: tag.into(),
            published_at: Some(at.into()),
        }
    }

    fn run(line: &str, gh: &FakeGitHub, nix: FakeNix) -> Outcome {
        let lock = FlakeLock::parse(LOCK).unwrap();
        resolve(&spec(line), gh, Some(&lock), &nix)
    }

    fn gh_with(n: u64, item: Item) -> FakeGitHub {
        let mut gh = FakeGitHub::default();
        gh.items.insert(n, item);
        gh
    }

    fn has(gh: &mut FakeGitHub, commit: &str, rev: &str) {
        gh.contains.insert((commit.into(), rev.into()));
    }

    #[test]
    fn open_item() {
        let gh = gh_with(
            1,
            Item {
                open: true,
                ..Item::default()
            },
        );
        assert_eq!(
            run("uptrail: github:a/b#1", &gh, FakeNix(None)).status,
            Status::Open
        );
    }

    #[test]
    fn closed_unmerged_pr() {
        let gh = gh_with(
            1,
            Item {
                is_pr: true,
                ..Item::default()
            },
        );
        let o = run("uptrail: github:a/b#1", &gh, FakeNix(None));
        assert_eq!(o.status, Status::Unknown);
        assert!(o.detail.contains("closed without merging"));
    }

    #[test]
    fn closed_issue_until_closed_ready() {
        let gh = gh_with(1, Item::default());
        assert_eq!(
            run("uptrail: github:a/b#1 until=closed", &gh, FakeNix(None)).status,
            Status::Ready
        );
    }

    #[test]
    fn merged_pr_until_merged_ready() {
        let gh = gh_with(1, merged_pr("C", "main"));
        assert_eq!(
            run("uptrail: github:a/b#1", &gh, FakeNix(None)).status,
            Status::Ready
        );
    }

    #[test]
    fn issue_closed_without_commit_unknown() {
        let gh = gh_with(1, Item::default());
        let o = run("uptrail: github:a/b#1", &gh, FakeNix(None));
        assert_eq!(o.status, Status::Unknown);
        assert!(o.detail.contains("tag the PR instead"));
        assert!(!o.error);
    }

    #[test]
    fn released_picks_oldest_containing() {
        let mut gh = gh_with(1, merged_pr("C", "main"));
        gh.releases = vec![
            rel("v3", "2026-08-01T00:00:00Z"),
            rel("v2", "2026-07-01T00:00:00Z"),
            rel("v1", "2026-05-01T00:00:00Z"),
        ];
        has(&mut gh, "C", "v2");
        has(&mut gh, "C", "v3");
        let o = run("uptrail: github:a/b#1 until=released", &gh, FakeNix(None));
        assert_eq!(o.status, Status::Ready);
        assert!(o.detail.contains("in v2"), "{}", o.detail);
    }

    #[test]
    fn released_none_is_merged() {
        let mut gh = gh_with(1, merged_pr("C", "main"));
        gh.releases = vec![rel("v1", "2026-07-01T00:00:00Z")];
        let o = run("uptrail: github:a/b#1 until=released", &gh, FakeNix(None));
        assert_eq!(o.status, Status::Merged);
        assert!(o.detail.contains("not in a release yet"));
    }

    #[test]
    fn nixpkgs_pr_in_lock_ready() {
        let mut gh = gh_with(9, merged_pr("C", "release-26.11"));
        has(&mut gh, "C", "LOCKREV");
        let o = run("uptrail: github:NixOS/nixpkgs#9", &gh, FakeNix(None));
        assert_eq!(o.status, Status::Ready);
        assert!(o.detail.contains("LOCKREV"));
    }

    #[test]
    fn nixpkgs_pr_in_branch_update() {
        let mut gh = gh_with(9, merged_pr("C", "release-26.11"));
        has(&mut gh, "C", "nixos-26.11");
        let o = run("uptrail: github:NixOS/nixpkgs#9", &gh, FakeNix(None));
        assert_eq!(o.status, Status::Update);
        assert!(o.detail.contains("nix flake update"));
    }

    #[test]
    fn nixpkgs_pr_needs_backport() {
        let gh = gh_with(9, merged_pr("C", "master"));
        let o = run("uptrail: github:NixOS/nixpkgs#9", &gh, FakeNix(None));
        assert_eq!(o.status, Status::Merged);
        assert!(o.detail.contains("backport"), "{}", o.detail);
    }

    #[test]
    fn unstable_never_needs_backport() {
        let gh = gh_with(9, merged_pr("C", "master"));
        let o = run(
            "uptrail: github:NixOS/nixpkgs#9 until=input input=nixpkgs-unstable",
            &gh,
            FakeNix(None),
        );
        assert_eq!(o.status, Status::Merged);
        assert_eq!(o.detail, "not in nixos-unstable yet");
    }

    #[test]
    fn nixpkgs_pr_not_in_branch_yet() {
        let gh = gh_with(9, merged_pr("C", "release-26.11"));
        let o = run("uptrail: github:NixOS/nixpkgs#9", &gh, FakeNix(None));
        assert_eq!(o.status, Status::Merged);
        assert!(o.detail.contains("not in nixos-26.11 yet"), "{}", o.detail);
    }

    #[test]
    fn input_pinned_tag_no_update() {
        let mut gh = gh_with(5, merged_pr("C", "main"));
        has(&mut gh, "C", "v1.3.2"); // can't happen for real, but must not matter
        gh.releases = vec![rel("v1.4.0", "2026-07-01T00:00:00Z")];
        has(&mut gh, "C", "v1.4.0");
        let o = run(
            "uptrail: github:peteonrails/voxtype#5 until=input input=voxtype",
            &gh,
            FakeNix(None),
        );
        assert_eq!(o.status, Status::Released);
        assert!(o.detail.contains("v1.4.0"));
    }

    #[test]
    fn input_in_lock_ready() {
        let mut gh = gh_with(5, merged_pr("C", "main"));
        has(&mut gh, "C", "VOXREV");
        let o = run(
            "uptrail: github:peteonrails/voxtype#5 until=input input=voxtype",
            &gh,
            FakeNix(None),
        );
        assert_eq!(o.status, Status::Ready);
    }

    #[test]
    fn input_wrong_repo_error() {
        let gh = gh_with(5, merged_pr("C", "main"));
        let o = run(
            "uptrail: github:a/b#5 until=input input=voxtype",
            &gh,
            FakeNix(None),
        );
        assert_eq!(o.status, Status::Unknown);
        assert!(o.error);
        assert!(o.detail.contains("not a/b"), "{}", o.detail);
    }

    #[test]
    fn missing_lock_error() {
        let gh = gh_with(9, merged_pr("C", "master"));
        let o = resolve(
            &spec("uptrail: github:NixOS/nixpkgs#9"),
            &gh,
            None,
            &FakeNix(None),
        );
        assert_eq!(o.status, Status::Unknown);
        assert!(o.error);
        assert!(o.detail.contains("flake.lock"));
    }

    #[test]
    fn other_repo_nixpkgs_ready() {
        let mut gh = gh_with(4706, merged_pr("C", "main"));
        gh.releases = vec![rel("v26.05", "2026-07-01T00:00:00Z")];
        has(&mut gh, "C", "v26.05");
        let o = run(
            "uptrail: github:niri-wm/niri#4706 until=nixpkgs pkg=niri",
            &gh,
            FakeNix(Some("26.05")),
        );
        assert_eq!(o.status, Status::Ready);
        assert!(
            o.detail.contains("released in v26.05; nixpkgs has 26.05"),
            "{}",
            o.detail
        );
    }

    #[test]
    fn other_repo_nixpkgs_older() {
        let mut gh = gh_with(4706, merged_pr("C", "main"));
        gh.releases = vec![rel("v26.05", "2026-07-01T00:00:00Z")];
        has(&mut gh, "C", "v26.05");
        let o = run(
            "uptrail: github:niri-wm/niri#4706 until=nixpkgs pkg=niri",
            &gh,
            FakeNix(Some("25.11")),
        );
        assert_eq!(o.status, Status::Released);
    }

    #[test]
    fn uncomparable_version_unknown() {
        let mut gh = gh_with(4706, merged_pr("C", "main"));
        gh.releases = vec![rel("v26.05", "2026-07-01T00:00:00Z")];
        has(&mut gh, "C", "v26.05");
        let o = run(
            "uptrail: github:niri-wm/niri#4706 until=nixpkgs pkg=niri",
            &gh,
            FakeNix(Some("unstable-2026-07-02")),
        );
        assert_eq!(o.status, Status::Unknown);
        assert!(!o.error);
        assert!(o.detail.contains("can't compare"));
    }

    #[test]
    fn nix_failure_is_error() {
        let mut gh = gh_with(4706, merged_pr("C", "main"));
        gh.releases = vec![rel("v26.05", "2026-07-01T00:00:00Z")];
        has(&mut gh, "C", "v26.05");
        let o = run(
            "uptrail: github:niri-wm/niri#4706 until=nixpkgs pkg=niri",
            &gh,
            FakeNix(None),
        );
        assert_eq!(o.status, Status::Unknown);
        assert!(o.error);
    }

    #[test]
    fn api_error_is_unknown_error() {
        let gh = FakeGitHub {
            fail: true,
            ..FakeGitHub::default()
        };
        let o = run("uptrail: github:a/b#1", &gh, FakeNix(None));
        assert_eq!(o.status, Status::Unknown);
        assert!(o.error);
        assert!(o.detail.contains("can't reach GitHub"));
    }

    fn fixed(line: &str, gh: &FakeGitHub, nix: FakeNix) -> Option<Fixed> {
        run(line, gh, nix).fixed
    }

    fn always(d: &str) -> Option<Fixed> {
        Some(Fixed::Always { detail: d.into() })
    }

    #[test]
    fn fixed_always_for_closed_merged_released() {
        let gh = gh_with(1, Item::default());
        assert_eq!(
            fixed("uptrail: github:a/b#1 until=closed", &gh, FakeNix(None)),
            always("closed")
        );
        let mut gh = gh_with(1, merged_pr("C", "main"));
        assert_eq!(
            fixed("uptrail: github:a/b#1", &gh, FakeNix(None)),
            always("merged")
        );
        gh.releases = vec![rel("v2", "2026-07-01T00:00:00Z")];
        has(&mut gh, "C", "v2");
        assert_eq!(
            fixed("uptrail: github:a/b#1 until=released", &gh, FakeNix(None)),
            always("in v2")
        );
    }

    #[test]
    fn fixed_none_while_open_or_unreleased() {
        let gh = gh_with(
            1,
            Item {
                open: true,
                ..Item::default()
            },
        );
        assert_eq!(fixed("uptrail: github:a/b#1", &gh, FakeNix(None)), None);
        let gh = gh_with(1, merged_pr("C", "main"));
        assert_eq!(
            fixed("uptrail: github:a/b#1 until=released", &gh, FakeNix(None)),
            None
        );
    }

    #[test]
    fn fixed_pkg_once_released_even_if_nixpkgs_is_older() {
        let mut gh = gh_with(4706, merged_pr("C", "main"));
        gh.releases = vec![rel("v26.05", "2026-07-01T00:00:00Z")];
        has(&mut gh, "C", "v26.05");
        let want = Some(Fixed::Pkg {
            input: "nixpkgs".into(),
            pkg: "niri".into(),
            version: "26.05".into(),
        });
        let line = "uptrail: github:niri-wm/niri#4706 until=nixpkgs pkg=niri";
        assert_eq!(fixed(line, &gh, FakeNix(Some("25.11"))), want);
        assert_eq!(fixed(line, &gh, FakeNix(Some("26.05"))), want);
    }

    #[test]
    fn fixed_since_when_branch_has_it() {
        let want = Some(Fixed::Since {
            input: "nixpkgs".into(),
            branch: "nixos-26.11".into(),
            since: 1_797_789_851,
        });
        let mut gh = gh_with(9, merged_pr("C", "release-26.11"));
        has(&mut gh, "C", "nixos-26.11");
        assert_eq!(
            fixed("uptrail: github:NixOS/nixpkgs#9", &gh, FakeNix(None)),
            want
        );
        has(&mut gh, "C", "LOCKREV");
        assert_eq!(
            fixed("uptrail: github:NixOS/nixpkgs#9", &gh, FakeNix(None)),
            want
        );
    }

    #[test]
    fn fixed_none_when_backport_needed_or_not_in_branch() {
        let gh = gh_with(9, merged_pr("C", "master"));
        assert_eq!(
            fixed("uptrail: github:NixOS/nixpkgs#9", &gh, FakeNix(None)),
            None
        );
        let line = "uptrail: github:NixOS/nixpkgs#9 until=input input=nixpkgs-unstable";
        assert_eq!(fixed(line, &gh, FakeNix(None)), None);
    }

    #[test]
    fn fixed_ref_for_tag_pinned_input() {
        let mut gh = gh_with(5, merged_pr("C", "main"));
        gh.releases = vec![rel("v1.4.0", "2026-07-01T00:00:00Z")];
        has(&mut gh, "C", "v1.4.0");
        let line = "uptrail: github:peteonrails/voxtype#5 until=input input=voxtype";
        let want = Some(Fixed::Ref {
            input: "voxtype".into(),
            version: "1.4.0".into(),
        });
        assert_eq!(fixed(line, &gh, FakeNix(None)), want);
        // Already in the pinned tag: the pin itself is the bar.
        has(&mut gh, "C", "VOXREV");
        let want = Some(Fixed::Ref {
            input: "voxtype".into(),
            version: "1.3.2".into(),
        });
        assert_eq!(fixed(line, &gh, FakeNix(None)), want);
    }

    #[test]
    fn fixed_none_on_error() {
        let gh = FakeGitHub {
            fail: true,
            ..FakeGitHub::default()
        };
        assert_eq!(fixed("uptrail: github:a/b#1", &gh, FakeNix(None)), None);
    }
}
