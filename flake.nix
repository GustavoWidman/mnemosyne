{
  description = "One memory for every agent on every machine";

  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs/nixos-unstable";
    crane.url = "github:ipetkov/crane";
    flake-parts.url = "github:hercules-ci/flake-parts";
    devshell.url = "github:numtide/devshell";
  };

  outputs =
    inputs@{
      flake-parts,
      crane,
      devshell,
      ...
    }:
    flake-parts.lib.mkFlake { inherit inputs; } (
      { self, flake-parts-lib, ... }:
      let
        common = flake-parts-lib.importApply ./nix/modules/common.nix { inherit self; };
      in
      {
        systems = [
          "aarch64-darwin"
          "aarch64-linux"
          "x86_64-linux"
        ];
        imports = [
          devshell.flakeModule
        ];

        # the server runs on NixOS; agents on any machine reach it with mnem
        flake.nixosModules.default.imports = [
          common
          ./nix/modules/nixos.nix
        ];

        perSystem =
          { pkgs, lib, ... }:
          let
            craneLib = crane.mkLib pkgs;
            mnemosyne = pkgs.callPackage ./nix/package.nix { inherit craneLib; };
          in
          {
            packages.default = mnemosyne;

            checks = {
              inherit mnemosyne;
            }
            // mnemosyne.passthru.checks
            // import ./nix/checks.nix { inherit pkgs lib self; };

            devshells.default = {
              packages = with pkgs; [
                cargo
                rustc
                clippy
                rustfmt
                rust-analyzer
                python3
              ];
              env = [
                {
                  name = "RUST_SRC_PATH";
                  value = "${pkgs.rustPlatform.rustLibSrc}";
                }
              ];

              motd = "";
            };
          };
      }
    );
}
