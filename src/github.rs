use crate::cache::{Cache, CacheMode};
use crate::reference::Ref;
use anyhow::{anyhow, Context};
use serde_json::Value;

const API: &str = "https://api.github.com";

/// What uptrail needs to know about an issue or pull request.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Item {
    pub is_pr: bool,
    pub open: bool,
    pub merged: bool,
    /// The merge commit of a merged PR, or the commit that closed an issue.
    pub fix_commit: Option<String>,
    pub closed_at: Option<String>,
    /// The branch a PR was merged into.
    pub base: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub tag: String,
    pub published_at: Option<String>,
}

pub trait GitHub {
    fn item(&self, r: &Ref) -> anyhow::Result<Item>;
    /// Does `rev` (a commit, branch or tag) contain `commit`?
    fn contains(&self, owner: &str, repo: &str, commit: &str, rev: &str) -> anyhow::Result<bool>;
    /// Newest first. Repos without releases give their newest 30 tags.
    fn releases(&self, owner: &str, repo: &str) -> anyhow::Result<Vec<Release>>;
    /// When `sha` was committed (its committer date), in Unix seconds.
    fn commit_time(&self, owner: &str, repo: &str, sha: &str) -> anyhow::Result<i64>;
}

pub struct Http {
    cache: Cache,
    token: Option<String>,
    agent: ureq::Agent,
}

impl Http {
    pub fn new(cache: Cache) -> Http {
        let token = if cache.mode() == CacheMode::Offline {
            None
        } else {
            find_token()
        };
        if token.is_none() && cache.mode() != CacheMode::Offline {
            eprintln!(
                "uptrail: no GitHub token (set GITHUB_TOKEN or run `gh auth login`); \
                 limited to 60 requests an hour"
            );
        }
        let agent = ureq::AgentBuilder::new()
            .timeout(std::time::Duration::from_secs(30))
            .redirects(5)
            .build();
        Http {
            cache,
            token,
            agent,
        }
    }

    /// GET a JSON document, through the cache.
    fn get(&self, path: &str) -> anyhow::Result<Value> {
        let url = format!("{API}{path}");
        if let Some(body) = self.cache.get(&url)? {
            return serde_json::from_str(&body).context("reading cached response");
        }
        match self.fetch(&url)? {
            (200, body) => {
                self.cache.put(&url, &body);
                serde_json::from_str(&body).context("parsing GitHub response")
            }
            (status, body) => Err(api_error(status, &body, &url)),
        }
    }

    /// One uncached request: status and body.
    fn fetch(&self, url: &str) -> anyhow::Result<(u16, String)> {
        let mut req = self
            .agent
            .get(url)
            .set("User-Agent", "uptrail")
            .set("Accept", "application/vnd.github+json")
            .set("X-GitHub-Api-Version", "2022-11-28");
        if let Some(t) = &self.token {
            req = req.set("Authorization", &format!("Bearer {t}"));
        }
        match req.call() {
            Ok(resp) => Ok((resp.status(), resp.into_string()?)),
            Err(ureq::Error::Status(code, resp)) => {
                Ok((code, resp.into_string().unwrap_or_default()))
            }
            Err(e) => Err(anyhow!("can't reach GitHub: {e}")),
        }
    }

    /// The commit whose push closed the issue, from its timeline (up to 500 events).
    fn closing_commit(&self, r: &Ref) -> anyhow::Result<Option<String>> {
        let mut commit = None;
        for page in 1..=5 {
            let events = self.get(&format!(
                "/repos/{}/{}/issues/{}/timeline?per_page=100&page={page}",
                r.owner, r.repo, r.number
            ))?;
            let events = events.as_array().cloned().unwrap_or_default();
            for e in &events {
                if e["event"] == "closed" {
                    commit = e["commit_id"].as_str().map(str::to_string);
                } else if e["event"] == "reopened" {
                    commit = None;
                }
            }
            if events.len() < 100 {
                break;
            }
        }
        Ok(commit)
    }
}

impl GitHub for Http {
    fn item(&self, r: &Ref) -> anyhow::Result<Item> {
        let issue = self.get(&format!(
            "/repos/{}/{}/issues/{}",
            r.owner, r.repo, r.number
        ))?;
        if issue.get("pull_request").is_some() {
            let pr = self.get(&format!("/repos/{}/{}/pulls/{}", r.owner, r.repo, r.number))?;
            let merged = pr["merged"].as_bool().unwrap_or(false);
            return Ok(Item {
                is_pr: true,
                open: pr["state"] == "open",
                merged,
                fix_commit: if merged {
                    pr["merge_commit_sha"].as_str().map(str::to_string)
                } else {
                    None
                },
                closed_at: pr["merged_at"]
                    .as_str()
                    .or(pr["closed_at"].as_str())
                    .map(str::to_string),
                base: pr["base"]["ref"].as_str().map(str::to_string),
            });
        }
        let open = issue["state"] == "open";
        Ok(Item {
            is_pr: false,
            open,
            merged: false,
            fix_commit: if open { None } else { self.closing_commit(r)? },
            closed_at: issue["closed_at"].as_str().map(str::to_string),
            base: None,
        })
    }

    fn contains(&self, owner: &str, repo: &str, commit: &str, rev: &str) -> anyhow::Result<bool> {
        let key = format!("contains:{owner}/{repo}:{commit}:{rev}");
        if let Some(v) = self.cache.get(&key)? {
            return Ok(v == "true");
        }
        let url = format!("{API}/repos/{owner}/{repo}/compare/{commit}...{rev}?per_page=1");
        let (status, body) = self.fetch(&url)?;
        let yes = match status {
            200 => {
                let v: Value = serde_json::from_str(&body).context("parsing compare")?;
                matches!(v["status"].as_str(), Some("ahead" | "identical"))
            }
            404 if body.contains("No common ancestor") => false,
            _ => return Err(api_error(status, &body, &url)),
        };
        // Once a rev contains a commit it always will; "not yet" can change.
        if yes {
            self.cache.put_permanent(&key, "true");
        } else {
            self.cache.put(&key, "false");
        }
        Ok(yes)
    }

    fn releases(&self, owner: &str, repo: &str) -> anyhow::Result<Vec<Release>> {
        let list = self.get(&format!("/repos/{owner}/{repo}/releases?per_page=30"))?;
        let releases: Vec<Release> = list
            .as_array()
            .into_iter()
            .flatten()
            .filter(|r| r["draft"] != true)
            .filter_map(|r| {
                Some(Release {
                    tag: r["tag_name"].as_str()?.to_string(),
                    published_at: r["published_at"].as_str().map(str::to_string),
                })
            })
            .collect();
        if !releases.is_empty() {
            return Ok(releases);
        }
        let tags = self.get(&format!("/repos/{owner}/{repo}/tags?per_page=30"))?;
        Ok(tags
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| {
                Some(Release {
                    tag: t["name"].as_str()?.to_string(),
                    published_at: None,
                })
            })
            .collect())
    }

    fn commit_time(&self, owner: &str, repo: &str, sha: &str) -> anyhow::Result<i64> {
        let key = format!("commit-time:{owner}/{repo}:{sha}");
        if let Some(v) = self.cache.get(&key)? {
            if let Ok(t) = v.parse() {
                return Ok(t);
            }
        }
        let c = self.get(&format!("/repos/{owner}/{repo}/commits/{sha}"))?;
        let date = c["commit"]["committer"]["date"]
            .as_str()
            .ok_or_else(|| anyhow!("commit {sha} has no committer date"))?;
        let t = unix_time(date).ok_or_else(|| anyhow!("can't read the time {date:?}"))?;
        // A commit's time never changes.
        self.cache.put_permanent(&key, &t.to_string());
        Ok(t)
    }
}

/// Unix seconds from an RFC 3339 time (`2026-12-20T18:04:11Z`, or with a
/// `+hh:mm`/`-hh:mm` offset). Fractional seconds are ignored.
pub fn unix_time(s: &str) -> Option<i64> {
    let num = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    let b = s.as_bytes();
    if b.len() < 20
        || b[4] != b'-'
        || b[7] != b'-'
        || !matches!(b[10], b'T' | b't')
        || b[13] != b':'
        || b[16] != b':'
    {
        return None;
    }
    let (y, mo, d) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (h, mi, sec) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    let mut rest = &s[19..];
    if let Some(frac) = rest.strip_prefix('.') {
        rest = frac.trim_start_matches(|c: char| c.is_ascii_digit());
    }
    let offset = match rest {
        "Z" | "z" => 0,
        _ => {
            let sign = match rest.as_bytes().first()? {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            let (oh, om) = rest[1..].split_once(':')?;
            sign * (oh.parse::<i64>().ok()? * 3600 + om.parse::<i64>().ok()? * 60)
        }
    };
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    // Days from 1970-01-01 to y-mo-d (Howard Hinnant's days_from_civil).
    let y = if mo <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((mo + 9) % 12) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + h * 3600 + mi * 60 + sec - offset)
}

fn api_error(status: u16, body: &str, url: &str) -> anyhow::Error {
    let message = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v["message"].as_str().map(str::to_string))
        .unwrap_or_default();
    if (status == 403 || status == 429) && message.to_lowercase().contains("rate limit") {
        return anyhow!("GitHub rate limit reached; set GITHUB_TOKEN or run `gh auth login`");
    }
    anyhow!("GitHub answered {status} for {url}: {message}")
}

/// `GITHUB_TOKEN`, else `gh auth token`.
fn find_token() -> Option<String> {
    if let Ok(t) = std::env::var("GITHUB_TOKEN") {
        if !t.trim().is_empty() {
            return Some(t.trim().to_string());
        }
    }
    let out = std::process::Command::new("gh")
        .args(["auth", "token"])
        .output()
        .ok()?;
    let t = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (out.status.success() && !t.is_empty()).then_some(t)
}

#[cfg(test)]
mod tests {
    use super::unix_time;

    #[test]
    fn parses_github_times() {
        assert_eq!(unix_time("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(unix_time("2026-12-20T18:04:11Z"), Some(1_797_789_851));
        assert_eq!(unix_time("2000-02-29T12:00:00Z"), Some(951_825_600));
        assert_eq!(unix_time("2026-12-20T10:04:11-08:00"), Some(1_797_789_851));
        assert_eq!(unix_time("yesterday"), None);
    }
}
