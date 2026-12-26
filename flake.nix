{
  description = "One memory for every agent on every machine";

  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs/nixos-unstable";
    crane.url = "github:ipetkov/crane";
    flake-parts.url = "github:hercules-ci/flake-parts";
    devshell.url = "github:numtide/devshell";
    bun2nix = {
      url = "github:baileyluTCD/bun2nix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    inputs@{
      flake-parts,
      crane,
      devshell,
      bun2nix,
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

        flake.nixosModules.default.imports = [
          common
          ./nix/modules/nixos.nix
        ];

        perSystem =
          {
            pkgs,
            lib,
            system,
            ...
          }:
          let
            craneLib = crane.mkLib pkgs;
            mnemosyne = pkgs.callPackage ./nix/package.nix { inherit craneLib; };
            bunLib = bun2nix.packages.${system}.default;
            web = pkgs.callPackage ./nix/web.nix {
              bun2nix = bunLib;
              inherit mnemosyne;
            };
          in
          {
            packages = {
              default = mnemosyne;
              inherit web;
            };

            checks = {
              inherit mnemosyne web;
            }
            // mnemosyne.passthru.checks
            // lib.mapAttrs' (name: lib.nameValuePair "web-${name}") web.passthru.checks
            // lib.optionalAttrs pkgs.stdenv.hostPlatform.isLinux {
              nixos = pkgs.testers.runNixOSTest (import ./nix/test.nix { inherit self; });
            };

            devshells.default = {
              packages = with pkgs; [
                cargo
                rustc
                clippy
                rustfmt
                rust-analyzer
                python3
                bun
                nodejs
              ];
              env = [
                {
                  name = "RUST_SRC_PATH";
                  value = "${pkgs.rustPlatform.rustLibSrc}";
                }
                # the browsers of the Playwright release web/package.json pins
                {
                  name = "PLAYWRIGHT_BROWSERS_PATH";
                  value = "${pkgs.playwright-driver.browsers}";
                }
                {
                  name = "PLAYWRIGHT_SKIP_VALIDATE_HOST_REQUIREMENTS";
                  value = "1";
                }
              ];

              commands = [
                {
                  name = "demo";
                  help = "serve the dashboard over a made-up bank at http://127.0.0.1:45732";
                  command = ''
                    set -eu
                    cd "$PRJ_ROOT"
                    cargo build --release
                    (cd web && bun install --frozen-lockfile && bun run build)
                    dir=$(mktemp -d)
                    trap 'rm -rf "$dir"' EXIT
                    target/release/mnemosyned token demo > "$dir/token"
                    grep '^demo ' "$dir/token" > "$dir/tokens"
                    target/release/mnemosyned --access public --tokens-file "$dir/tokens" \
                      --database "$dir/memory.sqlite" --web web/build &
                    server=$!
                    trap 'kill "$server"; wait "$server"; rm -rf "$dir"' EXIT
                    MNEMOSYNE_TOKEN=$(sed -n 2p "$dir/token")
                    export MNEMOSYNE_TOKEN MNEMOSYNE_URL=http://127.0.0.1:45732
                    bun web/scripts/demo.ts > "$dir/demo.json"
                    until target/release/mnem init > "$dir/init" 2>&1; do sleep 0.1; done
                    target/release/mnem import "$dir/demo.json"
                    wait "$server"
                  '';
                }
                {
                  name = "e2e";
                  help = "build the server and the dashboard, then test them together on a desktop and a phone";
                  command = ''
                    set -eu
                    cd "$PRJ_ROOT"
                    cargo build --release
                    cd web
                    bun install --frozen-lockfile
                    bun run build
                    bunx playwright test "$@"
                  '';
                }
                {
                  name = "lock-web";
                  help = "regenerate web/.bun.nix from web/bun.lock";
                  # bun2nix refuses lockfileVersion 2, although the package layout it reads is the
                  # same as in version 1
                  command = ''
                    set -eu
                    cd "$PRJ_ROOT/web"
                    lock=$(mktemp)
                    trap 'rm -f "$lock"' EXIT
                    sed 's/"lockfileVersion": 2,/"lockfileVersion": 1,/' bun.lock > "$lock"
                    ${lib.getExe bunLib} --lock-file "$lock" --output-file .bun.nix
                  '';
                }
              ];

              motd = "";
            };
          };
      }
    );
}
