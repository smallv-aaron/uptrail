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
}

pub struct Http {
    cache: Cache,
    token: Option<String>,
    agent: ureq::Agent,
}

impl Http {
    pub fn new(cache: Cache) -> Http {
        let token = if cache.mode() == CacheMode::Offline { None } else { find_token() };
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
        Http { cache, token, agent }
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
            Err(ureq::Error::Status(code, resp)) => Ok((code, resp.into_string().unwrap_or_default())),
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
        let issue = self.get(&format!("/repos/{}/{}/issues/{}", r.owner, r.repo, r.number))?;
        if issue.get("pull_request").is_some() {
            let pr = self.get(&format!("/repos/{}/{}/pulls/{}", r.owner, r.repo, r.number))?;
            let merged = pr["merged"].as_bool().unwrap_or(false);
            return Ok(Item {
                is_pr: true,
                open: pr["state"] == "open",
                merged,
                fix_commit: if merged { pr["merge_commit_sha"].as_str().map(str::to_string) } else { None },
                closed_at: pr["merged_at"].as_str().or(pr["closed_at"].as_str()).map(str::to_string),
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
            .filter_map(|t| Some(Release { tag: t["name"].as_str()?.to_string(), published_at: None }))
            .collect())
    }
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
    let out = std::process::Command::new("gh").args(["auth", "token"]).output().ok()?;
    let t = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (out.status.success() && !t.is_empty()).then_some(t)
}

