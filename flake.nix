{
  description = "uptrail: tells you when the upstream fix your workaround waits on has arrived";

  # Same nixpkgs as ~/nixos-config, so nothing new is downloaded.
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/d33083e70a19ddc785e800fe616d5458c4651efb";

  outputs =
    { self, nixpkgs }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" ];
      forAll = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      # Rebuild-time warnings (nix/lib.nix); the modules set them up.
      lib = import ./nix/lib.nix { inherit (nixpkgs) lib; };
      nixosModules.default = ./nix/module.nix;
      homeManagerModules.default = ./nix/module.nix;

      checks = forAll (pkgs: {
        package = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
        # Fails when a change isn't `cargo fmt`-formatted.
        fmt = pkgs.runCommand "uptrail-fmt" { nativeBuildInputs = [ pkgs.cargo pkgs.rustfmt ]; } ''
          cd ${pkgs.lib.cleanSource ./.}
          cargo fmt --check
          touch $out
        '';
        lib =
          let
            failures = import ./nix/tests.nix {
              inherit (pkgs) lib;
              uptrail = self.lib;
            };
          in
          if failures == [ ] then
            pkgs.runCommand "uptrail-lib-tests" { } "touch $out"
          else
            throw "uptrail lib tests failed: ${builtins.toJSON failures}";
      });

      packages = forAll (pkgs: {
        default = pkgs.rustPlatform.buildRustPackage {
          pname = "uptrail";
          version = (builtins.fromTOML (builtins.readFile ./Cargo.toml)).package.version;
          src = pkgs.lib.cleanSource ./.;
          cargoLock.lockFile = ./Cargo.lock;
          meta = {
            description = "Tells you when the upstream fix your workaround waits on has arrived";
            license = pkgs.lib.licenses.mit;
            mainProgram = "uptrail";
          };
        };
      });

      devShells = forAll (pkgs: {
        default = pkgs.mkShell {
          packages = with pkgs; [ cargo rustc clippy rustfmt rust-analyzer ];
        };
      });
    };
}
