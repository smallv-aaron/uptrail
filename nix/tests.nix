# Cases for nix/lib.nix, run by `nix flake check` (checks.<system>.lib).
# Returns the failures from lib.runTests; [ ] means all passed.
{ lib, uptrail }:
let
  lock = {
    nodes = {
      root.inputs = {
        nixpkgs = "nixpkgs_2";
        nixpkgs-unstable = "nixpkgs-unstable";
        voxtype = "voxtype";
        home-manager = "home-manager";
        hm-nixpkgs = [ "home-manager" "nixpkgs" ];
      };
      home-manager.inputs.nixpkgs = [ "nixpkgs" ];
      nixpkgs_2 = {
        locked.lastModified = 2000;
        original.ref = "nixos-26.11";
      };
      nixpkgs-unstable = {
        locked.lastModified = 1500;
        original.ref = "nixos-unstable";
      };
      voxtype.original.ref = "v1.4.2";
    };
  };
  versions = {
    nixpkgs.niri = "26.05.1";
    nixpkgs.kakoune-unwrapped = "2026.05.21";
    nixpkgs."python3Packages.foo" = "unstable-2026-01-01";
  };
  pkgVersion = input: pkg: versions.${input}.${pkg} or null;

  run =
    waits:
    uptrail.evaluate {
      status = {
        version = 1;
        inherit waits;
      };
      inherit lock pkgVersion;
    };
  wait = fixed: {
    location = "a.nix:3";
    ref = "a/b#1";
    note = null;
    inherit fixed;
  };
in
lib.runTests {
  testAlways = {
    expr = run [ (wait { kind = "always"; detail = "merged"; }) ];
    expected = [ "uptrail: a.nix:3: a/b#1 is merged; the workaround can go" ];
  };
  testNote = {
    expr = run [ ((wait { kind = "always"; detail = "in v2"; }) // { note = "drop the overlay"; }) ];
    expected = [ "uptrail: a.nix:3: a/b#1 is in v2; the workaround can go (drop the overlay)" ];
  };
  testPkgReached = {
    expr = run [ (wait { kind = "pkg"; input = "nixpkgs"; pkg = "niri"; version = "26.05"; }) ];
    expected = [
      "uptrail: a.nix:3: a/b#1 is fixed in niri 26.05, and nixpkgs has 26.05.1; the workaround can go"
    ];
  };
  testPkgNotYet = {
    expr = run [ (wait { kind = "pkg"; input = "nixpkgs"; pkg = "niri"; version = "26.06"; }) ];
    expected = [ ];
  };
  testPkgLeadingZeros = {
    expr = run [ (wait { kind = "pkg"; input = "nixpkgs"; pkg = "kakoune-unwrapped"; version = "2026.05.09"; }) ];
    expected = [
      "uptrail: a.nix:3: a/b#1 is fixed in kakoune-unwrapped 2026.05.09, and nixpkgs has 2026.05.21; the workaround can go"
    ];
  };
  testPkgUncomparableOrMissing = {
    expr = run [
      (wait { kind = "pkg"; input = "nixpkgs"; pkg = "python3Packages.foo"; version = "1.0"; })
      (wait { kind = "pkg"; input = "nixpkgs"; pkg = "nope"; version = "1.0"; })
      (wait { kind = "pkg"; input = "missing"; pkg = "niri"; version = "1.0"; })
    ];
    expected = [ ];
  };
  testSinceReached = {
    expr = run [ (wait { kind = "since"; input = "nixpkgs"; branch = "nixos-26.11"; since = 2000; }) ];
    expected = [ "uptrail: a.nix:3: a/b#1 is in your locked nixpkgs; the workaround can go" ];
  };
  testSinceTooOld = {
    expr = run [ (wait { kind = "since"; input = "nixpkgs-unstable"; branch = "nixos-unstable"; since = 1501; }) ];
    expected = [ ];
  };
  testSinceOtherBranch = {
    # The input moved to another branch: the date says nothing there.
    expr = run [ (wait { kind = "since"; input = "nixpkgs"; branch = "nixos-unstable"; since = 1; }) ];
    expected = [ ];
  };
  testSinceFollows = {
    expr = run [ (wait { kind = "since"; input = "hm-nixpkgs"; branch = "nixos-26.11"; since = 1; }) ];
    expected = [ "uptrail: a.nix:3: a/b#1 is in your locked hm-nixpkgs; the workaround can go" ];
  };
  testRefReached = {
    expr = run [ (wait { kind = "ref"; input = "voxtype"; version = "1.4.0"; }) ];
    expected = [
      "uptrail: a.nix:3: a/b#1 is fixed in 1.4.0, and voxtype is pinned to v1.4.2; the workaround can go"
    ];
  };
  testRefNotYet = {
    expr = run [ (wait { kind = "ref"; input = "voxtype"; version = "1.5.0"; }) ];
    expected = [ ];
  };
  testUnknownKindIgnored = {
    expr = run [ (wait { kind = "someday"; }) ];
    expected = [ ];
  };
  testNewerFormat = {
    expr = uptrail.evaluate {
      status = { version = 2; waits = [ ]; };
      inherit lock pkgVersion;
    };
    expected = [
      "uptrail: uptrail.status.json has format 2, newer than this uptrail understands; update the uptrail flake input"
    ];
  };
  testWarningsReadsTheFlake = {
    expr = uptrail.warnings {
      system = "x86_64-linux";
      self = {
        outPath = ./fixture;
        inputs.nixpkgs.legacyPackages.x86_64-linux = {
          niri.version = "26.05";
          broken.version = throw "marked broken";
          # A removed package's alias throws as soon as it is looked at.
          removed = throw "removed: use something else";
        };
      };
    };
    expected = [
      "uptrail: nix/desktop/niri.nix:11: niri-wm/niri#4706 is fixed in niri 26.05, and nixpkgs has 26.05; the workaround can go"
      "uptrail: uptrail.toml:4: NixOS/nixpkgs#603364 is in your locked nixpkgs; the workaround can go (Immich v4)"
    ];
  };
  testWarningsWithoutStatusFile = {
    expr = uptrail.warnings {
      system = "x86_64-linux";
      self = {
        outPath = ./.;
        inputs = { };
      };
    };
    expected = [ ];
  };
  testAtLeastMatchesRust = {
    # The cases of version::at_least's tests in src/version.rs.
    expr = map (p: uptrail.atLeast (builtins.elemAt p 0) (builtins.elemAt p 1)) [
      [ "26.05" "v26.05" ]
      [ "26.05.1" "v26.05" ]
      [ "25.11" "v26.05" ]
      [ "1.10.0" "1.9.9" ]
      [ "1.2.3-rc1" "1.2.3" ]
      [ "26.05" "v26.05.1" ]
      [ "unstable-2026-12-01" "v1.0" ]
      [ "1.0" "nightly" ]
    ];
    expected = [ true true false true true false null null ];
  };
}
