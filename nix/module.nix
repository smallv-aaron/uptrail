# The NixOS and Home Manager modules: the same option, adding to `warnings`.
# Use one of them per configuration, or each warning shows twice.
{ config, lib, pkgs, ... }:
let
  uptrail = import ./lib.nix { inherit lib; };
  cfg = config.uptrail;
in
{
  options.uptrail.flake = lib.mkOption {
    type = lib.types.nullOr lib.types.raw;
    default = null;
    example = lib.literalExpression "inputs.self";
    description = ''
      The flake this configuration comes from (its `self`). On every
      evaluation its uptrail.status.json, written by `uptrail check --write`,
      is checked against its flake.lock, and each fix that has arrived adds a
      warning. The file must be tracked by git for the flake to see it.
    '';
  };

  config.warnings = lib.mkIf (cfg.flake != null) (
    uptrail.warnings {
      self = cfg.flake;
      system = pkgs.stdenv.hostPlatform.system;
    }
  );
}
