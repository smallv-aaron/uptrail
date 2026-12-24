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
