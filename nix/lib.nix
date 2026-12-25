# Rebuild-time warnings from uptrail.status.json, which `uptrail check
# --write` keeps up to date. Everything here is pure: it reads only the
# flake's own files and its locked inputs, so it runs inside
# `nixos-rebuild` without network.
{ lib }:
let
  # Leading numeric parts, like version::numbers in src/version.rs:
  # "v1.2.3-rc1" → [ 1 2 3 ]. [ ] when the version doesn't start with one.
  numbers =
    v:
    let
      bare = lib.removePrefix "v" (lib.removePrefix "V" v);
      parts = lib.filter lib.isString (builtins.split "[.+-]" bare);
      go =
        ps:
        if ps == [ ] || builtins.match "[0-9]+" (lib.head ps) == null then
          [ ]
        else
          [ (lib.toIntBase10 (lib.head ps)) ] ++ go (lib.tail ps);
    in
    go parts;

  # Is `have` at least `want`? null when either can't be read.
  atLeast =
    have: want:
    let
      a = numbers have;
      b = numbers want;
      len = lib.max (lib.length a) (lib.length b);
      pad = l: l ++ lib.replicate (len - lib.length l) 0;
      ge =
        x: y:
        if x == [ ] then
          true
        else if lib.head x != lib.head y then
          lib.head x > lib.head y
        else
          ge (lib.tail x) (lib.tail y);
    in
    if a == [ ] || b == [ ] then null else ge (pad a) (pad b);

  # The lock node of a root input, following `follows` paths.
  inputNode =
    lock: name:
    let
      nodes = lock.nodes or { };
      resolve =
        target:
        if lib.isString target then
          target
        else if lib.isList target then
          lib.foldl' (node: seg: if node == null then null else resolve (nodes.${node}.inputs.${seg} or null)) "root" target
        else
          null;
      node = resolve (nodes.root.inputs.${name} or null);
    in
    if node == null then null else nodes.${node} or null;

  # What the lock now says about one entry's fix, or null when it isn't in.
  reached =
    { lock, pkgVersion }:
    w:
    let
      f = w.fixed;
      node = inputNode lock f.input;
      ref = if node == null then null else node.original.ref or null;
    in
    if f.kind == "always" then
      "${w.ref} is ${f.detail}"
    else if f.kind == "pkg" then
      let
        have = pkgVersion f.input f.pkg;
      in
      if have != null && atLeast have f.version == true then
        "${w.ref} is fixed in ${f.pkg} ${f.version}, and ${f.input} has ${have}"
      else
        null
    else if f.kind == "since" then
      if ref == f.branch && (node.locked.lastModified or 0) >= f.since then
        "${w.ref} is in your locked ${f.input}"
      else
        null
    else if f.kind == "ref" then
      if ref != null && atLeast ref f.version == true then
        "${w.ref} is fixed in ${f.version}, and ${f.input} is pinned to ${ref}"
      else
        null
    else
      # A kind from a newer uptrail: say nothing rather than guess.
      null;

  # Warnings for every entry whose fix the lock has.
  #   status:     uptrail.status.json, parsed
  #   lock:       flake.lock, parsed
  #   pkgVersion: input name → attribute path → version string or null
  evaluate =
    {
      status,
      lock,
      pkgVersion,
    }:
    if (status.version or 0) != 1 then
      [
        "uptrail: uptrail.status.json has format ${toString (status.version or "?")}, newer than this uptrail understands; update the uptrail flake input"
      ]
    else
      lib.concatMap (
        w:
        let
          msg = reached { inherit lock pkgVersion; } w;
          note = lib.optionalString (w.note or null != null) " (${w.note})";
        in
        lib.optional (msg != null) "uptrail: ${w.location}: ${msg}; the workaround can go${note}"
      ) (status.waits or [ ]);

  # Warnings for a flake, from its own uptrail.status.json and flake.lock.
  # `self` is the flake (its outputs' `self`); no status file, no warnings.
  # The file must be tracked by git for the flake to see it.
  warnings =
    { self, system }:
    let
      file = name: "${self.outPath}/${name}";
      readJSON = name: builtins.fromJSON (builtins.readFile (file name));
      pkgVersion =
        input: pkg:
        let
          set = self.inputs.${input}.legacyPackages.${system} or null;
          # Inside tryEval: a removed package's alias throws when looked at,
          # and a warning must never break the rebuild.
          version = builtins.tryEval (
            let
              drv = lib.attrByPath (lib.splitString "." pkg) null set;
            in
            if set == null || drv == null then null else drv.version or null
          );
        in
        if version.success && lib.isString version.value then version.value else null;
    in
    if !builtins.pathExists (file "uptrail.status.json") then
      [ ]
    else
      evaluate {
        status = readJSON "uptrail.status.json";
        lock = if builtins.pathExists (file "flake.lock") then readJSON "flake.lock" else { };
        inherit pkgVersion;
      };
in
{
  inherit atLeast evaluate warnings;
}
