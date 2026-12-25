use std::process::Command;

#[test]
fn list_shows_good_and_bad_tags() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(
        d.path().join("a.nix"),
        "# uptrail: github:niri-wm/niri#4706 until=nixpkgs pkg=niri\n# uptrail: github:a/b#7 when=later\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_uptrail"))
        .args(["list"])
        .arg(d.path())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(2), "{stdout}");
    assert!(stdout.contains("niri-wm/niri#4706"), "{stdout}");
    assert!(stdout.contains("github:a/b#7"), "{stdout}");
    assert!(stdout.contains("INVALID"), "{stdout}");
    assert!(stdout.contains("until=nixpkgs"), "{stdout}");
}

#[test]
fn list_json_is_an_array() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("a.kdl"), "// uptrail: github:a/b#1\n").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_uptrail"))
        .args(["list", "--json"])
        .arg(d.path())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v[0]["reference"], "a/b#1");
    assert_eq!(v[0]["status"], serde_json::Value::Null);
}

#[test]
fn check_without_tags_needs_no_network() {
    let d = tempfile::tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_uptrail"))
        .args(["check", "--offline"])
        .arg(d.path())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
}

#[test]
fn check_write_keeps_entry_when_check_fails() {
    let d = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("a.nix"), "\n# uptrail: github:a/b#1\n").unwrap();
    let old = r#"{"version":1,"waits":[{"location":"a.nix:1","ref":"a/b#1","note":null,"fixed":{"kind":"always","detail":"merged"}}]}"#;
    std::fs::write(d.path().join("uptrail.status.json"), old).unwrap();
    // Offline with an empty cache: the check fails, so the old entry stays,
    // at the tag's new line.
    let out = Command::new(env!("CARGO_BIN_EXE_uptrail"))
        .args(["check", "--offline", "--write"])
        .arg(d.path())
        .env("XDG_CACHE_HOME", cache.path())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    let text = std::fs::read_to_string(d.path().join("uptrail.status.json")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["waits"][0]["location"], "a.nix:2", "{text}");
    assert_eq!(v["waits"][0]["fixed"]["detail"], "merged", "{text}");
}

#[test]
fn check_write_without_fixes_writes_empty_list() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(
        d.path().join("a.nix"),
        "# uptrail: github:a/b#1 when=later\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_uptrail"))
        .args(["check", "--offline", "--write"])
        .arg(d.path())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    let text = std::fs::read_to_string(d.path().join("uptrail.status.json")).unwrap();
    assert_eq!(text, "{\n  \"version\": 1,\n  \"waits\": []\n}\n");
}
