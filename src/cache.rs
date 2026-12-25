use std::path::PathBuf;
use std::time::Duration;

/// How long an ordinary cached answer stays fresh.
pub const TTL: Duration = Duration::from_secs(3600);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheMode {
    Normal,
    /// Only use the cache; a miss is an error.
    Offline,
    /// Never read the cache (still write it).
    Refresh,
}

pub struct Cache {
    dir: PathBuf,
    mode: CacheMode,
}

impl Cache {
    /// `$XDG_CACHE_HOME/uptrail`, else `~/.cache/uptrail`.
    pub fn new(mode: CacheMode) -> Cache {
        let base = std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
            .unwrap_or_else(std::env::temp_dir);
        Cache::at(base.join("uptrail"), mode)
    }

    pub fn at(dir: PathBuf, mode: CacheMode) -> Cache {
        Cache { dir, mode }
    }

    pub fn mode(&self) -> CacheMode {
        self.mode
    }

    /// A cached body, or `None` on a miss. In offline mode a miss is an error.
    pub fn get(&self, key: &str) -> anyhow::Result<Option<String>> {
        if self.mode == CacheMode::Refresh {
            return Ok(None);
        }
        if let Ok(body) = std::fs::read_to_string(self.path("permanent", key)) {
            return Ok(Some(body));
        }
        let path = self.path("ttl", key);
        if let Ok(meta) = std::fs::metadata(&path) {
            let fresh = meta
                .modified()
                .ok()
                .and_then(|m| m.elapsed().ok())
                .is_some_and(|age| age < TTL);
            // Offline, a stale answer beats none.
            if fresh || self.mode == CacheMode::Offline {
                if let Ok(body) = std::fs::read_to_string(&path) {
                    return Ok(Some(body));
                }
            }
        }
        if self.mode == CacheMode::Offline {
            anyhow::bail!("not cached (offline): {key}");
        }
        Ok(None)
    }

    pub fn put(&self, key: &str, body: &str) {
        self.write("ttl", key, body);
    }

    /// Stored forever: for answers that can't change.
    pub fn put_permanent(&self, key: &str, body: &str) {
        self.write("permanent", key, body);
    }

    /// The cache is best effort: a failed write only costs a later request.
    fn write(&self, kind: &str, key: &str, body: &str) {
        let path = self.path(kind, key);
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, body);
    }

    fn path(&self, kind: &str, key: &str) -> PathBuf {
        let name: String = key
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .take(150)
            .collect();
        // FNV-1a keeps names short and distinct (`a/b` vs `a_b`).
        let hash = key.bytes().fold(0xcbf29ce484222325u64, |h, b| {
            (h ^ b as u64).wrapping_mul(0x100000001b3)
        });
        self.dir.join(kind).join(format!("{name}-{hash:016x}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::time::SystemTime;

    fn cache(dir: &tempfile::TempDir, mode: CacheMode) -> Cache {
        Cache::at(dir.path().to_path_buf(), mode)
    }

    #[test]
    fn cache_roundtrip() {
        let d = tempfile::tempdir().unwrap();
        let c = cache(&d, CacheMode::Normal);
        c.put("https://api.github.com/x?y=1", "body");
        assert_eq!(
            c.get("https://api.github.com/x?y=1").unwrap().as_deref(),
            Some("body")
        );
        assert_eq!(c.get("https://api.github.com/other").unwrap(), None);
    }

    fn age_all(d: &tempfile::TempDir) {
        let old = SystemTime::now() - Duration::from_secs(7200);
        for e in walk(d.path()) {
            File::options()
                .write(true)
                .open(&e)
                .unwrap()
                .set_modified(old)
                .unwrap();
        }
    }

    fn walk(p: &std::path::Path) -> Vec<PathBuf> {
        let mut out = vec![];
        for e in std::fs::read_dir(p).unwrap() {
            let e = e.unwrap().path();
            if e.is_dir() {
                out.extend(walk(&e))
            } else {
                out.push(e)
            }
        }
        out
    }

    #[test]
    fn cache_expired_is_miss() {
        let d = tempfile::tempdir().unwrap();
        let c = cache(&d, CacheMode::Normal);
        c.put("k", "body");
        age_all(&d);
        assert_eq!(c.get("k").unwrap(), None);
    }

    #[test]
    fn permanent_never_expires() {
        let d = tempfile::tempdir().unwrap();
        let c = cache(&d, CacheMode::Normal);
        c.put_permanent("k", "body");
        age_all(&d);
        assert_eq!(c.get("k").unwrap().as_deref(), Some("body"));
    }

    #[test]
    fn offline_miss_errors() {
        let d = tempfile::tempdir().unwrap();
        let err = cache(&d, CacheMode::Offline)
            .get("k")
            .unwrap_err()
            .to_string();
        assert!(err.contains("not cached (offline)"), "{err}");
    }

    #[test]
    fn offline_uses_expired() {
        let d = tempfile::tempdir().unwrap();
        cache(&d, CacheMode::Normal).put("k", "body");
        age_all(&d);
        assert_eq!(
            cache(&d, CacheMode::Offline).get("k").unwrap().as_deref(),
            Some("body")
        );
    }

    #[test]
    fn similar_keys_dont_collide() {
        let d = tempfile::tempdir().unwrap();
        let c = cache(&d, CacheMode::Normal);
        c.put("a/b", "slash");
        c.put("a_b", "underscore");
        assert_eq!(c.get("a/b").unwrap().as_deref(), Some("slash"));
        let long = "x".repeat(1000);
        c.put(&long, "long");
        assert_eq!(c.get(&long).unwrap().as_deref(), Some("long"));
    }

    #[test]
    fn refresh_ignores_cache() {
        let d = tempfile::tempdir().unwrap();
        cache(&d, CacheMode::Normal).put("k", "body");
        assert_eq!(cache(&d, CacheMode::Refresh).get("k").unwrap(), None);
    }
}
