{
  lib,
  stdenv,
  bun2nix,
  mesa,
  mnemosyne,
  nodejs,
  playwright-driver,
}:
let
  sources = [
    ../web/package.json
    ../web/bun.lock
    ../web/.npmrc
    ../web/tsconfig.json
    ../web/vite.config.ts
    ../web/index.html
    ../web/scripts/compress.ts
    ../web/src
    ../web/static
  ];

  source =
    extra:
    lib.fileset.toSource {
      root = ../.;
      fileset = lib.fileset.unions (sources ++ extra);
    };

  common = {
    inherit (mnemosyne) version;
    bunDeps = bun2nix.fetchBunDeps { bunNix = ../web/.bun.nix; };
    sourceRoot = "source/web";
    dontFixup = true;
  };

  # runs `script` in the web sources, with their dependencies installed
  check =
    name: extra: script:
    bun2nix.mkDerivation (
      common
      // {
        pname = "mnemosyne-web-${name}";
        src = source extra;
        buildPhase = ''
          runHook preBuild
          ${script}
          runHook postBuild
        '';
        installPhase = "touch $out";
      }
    );

  web = bun2nix.mkDerivation (
    common
    // {
      pname = "mnemosyne-web";
      src = source [ ];

      buildPhase = ''
        runHook preBuild
        bun --bun run build
        runHook postBuild
      '';

      installPhase = ''
        runHook preInstall
        mkdir -p $out
        cp -r build/. $out/
        runHook postInstall
      '';

      passthru.checks = {
        # among them, that the page reads the same lines at wake as the server
        unit = check "unit" [ ../tests/golden ] ''
          bun --bun run test
        '';
        # the size of what the page loads, and what its styles animate
        budget =
          check "budget"
            [
              ../web/scripts/budget.ts
              ../web/scripts/motion-lint.ts
              ../web/perf-budget.json
            ]
            ''
              bun --bun scripts/budget.ts ${web}
              bun --bun scripts/motion-lint.ts ${web}
            '';
        # types and formatting
        check =
          check "check"
            [
              ../web/scripts
              ../web/tests
              ../web/perf-budget.json
              ../web/static/manifest.webmanifest
              ../web/playwright.config.ts
              ../web/prettier.config.js
              ../web/.prettierignore
              ../web/.gitignore
            ]
            ''
              bun --bun run check
              bun --bun run lint
            '';
      }
      // lib.optionalAttrs stdenv.hostPlatform.isLinux {
        # the page in a desktop's and a phone's browser, on the server that ships
        e2e =
          (check "e2e" [ ../web/tests ../web/scripts/demo.ts ../web/playwright.config.ts ] ''
            export HOME=$TMPDIR
            node node_modules/@playwright/test/cli.js test
          '').overrideAttrs
            (old: {
              nativeBuildInputs = old.nativeBuildInputs ++ [ nodejs ];
              MNEMOSYNED = lib.getExe' mnemosyne "mnemosyned";
              MNEMOSYNE_WEB = web;
              PLAYWRIGHT_BROWSERS_PATH = playwright-driver.browsers;
              PLAYWRIGHT_SKIP_VALIDATE_HOST_REQUIREMENTS = "1";
              # WebKit opens no page without an EGL display, and a sandbox has no graphics driver
              __EGL_VENDOR_LIBRARY_FILENAMES = "${mesa}/share/glvnd/egl_vendor.d/50_mesa.json";
            });
      };

      meta = {
        description = "The dashboard mnemosyned serves";
        homepage = "https://github.com/GustavoWidman/mnemosyne";
        license = lib.licenses.mit;
      };
    }
  );
in
web
