/// Is version `have` at least the release `want_tag`?
/// `None` when either side doesn't start with a number.
pub fn at_least(have: &str, want_tag: &str) -> Option<bool> {
    let have = numbers(have)?;
    let want = numbers(want_tag)?;
    let len = have.len().max(want.len());
    let pad = |v: &[u64]| {
        (0..len)
            .map(|i| v.get(i).copied().unwrap_or(0))
            .collect::<Vec<_>>()
    };
    Some(pad(&have) >= pad(&want))
}

/// Leading numeric parts: `v1.2.3-rc1` → [1, 2, 3].
fn numbers(v: &str) -> Option<Vec<u64>> {
    let v = v.strip_prefix(['v', 'V']).unwrap_or(v);
    let parts: Vec<u64> = v
        .split(['.', '-', '+'])
        .map_while(|p| p.parse::<u64>().ok())
        .collect();
    (!parts.is_empty()).then_some(parts)
}

#[cfg(test)]
mod tests {
    use super::at_least;

    #[test]
    fn compares() {
        assert_eq!(at_least("26.05", "v26.05"), Some(true));
        assert_eq!(at_least("26.05.1", "v26.05"), Some(true));
        assert_eq!(at_least("25.11", "v26.05"), Some(false));
        assert_eq!(at_least("1.10.0", "1.9.9"), Some(true));
        assert_eq!(at_least("1.2.3-rc1", "1.2.3"), Some(true));
        assert_eq!(at_least("26.05", "v26.05.1"), Some(false));
    }

    #[test]
    fn uncomparable() {
        assert_eq!(at_least("unstable-2026-12-01", "v1.0"), None);
        assert_eq!(at_least("1.0", "nightly"), None);
    }
}
