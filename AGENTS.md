# agents

notes for coding agents working in this repository. the readme explains what mnemosyne is and how it works; this file says which checks to run when, and what no check sees.

## checks

- `cargo test`, `cargo clippy --all-targets -- --deny warnings` and `cargo fmt --check` for anything under `src/` or `tests/`.
- in `web/`: `bun run check`, `bun run test` and `bun run lint`, then `nix develop -c e2e`, which opens the page in a chromium desktop and a webkit phone on a real server.
- `nix flake check` runs all of it. on linux it also boots a nixos vm with the module, one that speaks tls, and one with a public address beside a fake tailscaled.

ci runs `nix flake check` on x86_64 linux and everything but the vm and the browsers on the other two systems. a pull request that changes no rust dependency reuses main's build of them, and one that does compiles them all again.

every pull request raises the version in `Cargo.toml` and `Cargo.lock`, or carries the `no-release` label. merging a new version releases it.

## generated files

- `web/.bun.nix` comes from `web/bun.lock`: `nix develop -c lock-web`.
- `tests/golden/*.txt` come from OptMem's own functions: `python3 tests/golden/generate.py <path to memo>`. they are what makes a memory wake the same here as there, so a change that needs new ones is a change of format.
- `docs/*.webp` are the readme's pictures and `docs/social.png` the card links to the repository show, which github only takes by hand in its settings: `nix develop -c demo` in one terminal, `bun scripts/pictures.ts` in `web/` in another. retake them when the page looks different. the script gives the same bytes for the same page.

pictures, fixtures and tests show the made-up memory of `web/scripts/demo.ts`. a real one says too much about its owner to be in a public repository.

## what agents read

every line the server answers with is read by a language model, and most of it in every session. so a reply says what happened, names the next command when there is one, and stops. a refusal says what to do instead. `tests/replies.rs` holds the wording, and `src/core/instructions.rs` is all an agent is told up front.

a command is one process, one connection, one request. anything that needs a second round trip costs every agent that much on every call.

## the page

- nothing may flicker or lag behind a finger. `web/scripts/frames.ts` zooms all the way in and out and prints how long every frame took. run it before and after a change to `web/src/lib/strata/`, on a machine with nothing else to do.
- `web/perf-budget.json` limits what the page loads, and `web/scripts/motion-lint.ts` refuses styles that animate anything but `transform`, `opacity` or `clip-path`.
- webkit in playwright is not safari on an iphone. what only the phone or its simulator shows, and has to be looked at there when `web/src/lib/view/Bank.svelte` changes:
  - installed on the home screen, ios blurs whatever is near the status bar unless an element that is solid, as wide as the screen and `sticky` or `fixed` touches the top edge. a pseudo-element doesn't count, and neither does one that something else covers.
  - safari keeps an old colour behind its bars for what is `fixed` when the appearance changes, so the page itself is `absolute`.
  - the keyboard moves the visual viewport and not the page, which `fit()` follows.
