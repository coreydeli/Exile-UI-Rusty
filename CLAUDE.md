# CLAUDE.md — Exile-UI-Rusty

This repository is a **Rust/Linux port** of Exile-UI (an AutoHotkey overlay for Path of Exile 1 & 2).

## Layout
- `crates/*`, `tools/eui-probe`: the Rust workspace (see `docs/adr/0011-workspace-and-crate-layout.md`).
- `data/`, `img/`: shared runtime assets. Do not change their formats.
- `Exile UI.ahk`, `modules/*.ahk`, `data/*.ahk`: **the AHK reference implementation. Read-only.** Never edit it.
- `docs/adr/`: architecture decisions (binding). `docs/specs/`: task specs. `docs/BACKLOG.md`: task list (architect-owned, do not edit).

## Before you write code
1. Read `docs/specs/00-conventions.md`, then your task spec and the ADRs it lists.
2. **Code reading = Codegraph** for all Rust code: run `codegraph sync` first, then
   `codegraph explore "<topic>"`, `codegraph node <Symbol|file>`, `codegraph query <name>`,
   `codegraph callers|callees|impact <symbol>`. Codegraph does not index AutoHotkey, so
   read the AHK reference with plain file reads, limited to the functions your spec names
   (`grep -n "^FunctionName(" modules/*.ahk` to find them).

## Build / test (no host Rust toolchain. Everything runs in Podman)
```bash
scripts/dev.sh check                                   # fmt --check + clippy -D warnings + tests (must pass before push)
scripts/dev.sh cargo test -p eui-core                  # any cargo command
scripts/dev.sh bash -c 'EUI_X11_TESTS=1 xvfb-run -a cargo test -p eui-platform -- --ignored'   # X11/Xvfb integration tests
```
- Container engine: **Podman** (not Docker). `CONTAINER_ENGINE` env var overrides.
- Wayland/PipeWire/KWin cannot run in the container. Those tests are `#[ignore]` behind
  `EUI_LIVE_TESTS=1` and get verified by the owner on CachyOS/KDE Plasma **Wayland**.
- Adding a dependency: add the version to root `[workspace.dependencies]` (alphabetical,
  one line), then `dep = { workspace = true }` in your crate. Commit the updated `Cargo.lock`.

## Hard rules
- **Wayland-first** (ADR-0015): never create X11 windows. X11 is only used to *talk to Xwayland* about the game window.
- Prefer existing Linux services/tools over new code (ADR-0002).
- Respect crate layering (ADR-0011). No feature code in platform/overlay crates.
- Never block the core thread (ADR-0010). No `KeyWait`/`Sleep`-style loops.
- User-visible strings come from `data/<lang>/UI.txt` via `eui-i18n`.

## Git (ADR-0012)
- Branch from the base named in your spec: `feature/T<NN>-<slug>`, `bug/…`, `hotfix/…`, `chore/…`.
- Conventional Commits. Push your branch. Open a PR **into `Beta`** with `gh pr create --repo coreydeli/Exile-UI-Rusty --base Beta` (the `--repo` is required: this is a fork, and gh otherwise targets upstream)
  using `.github/pull_request_template.md`. If stacked, say `Stacked on #<n>` in the body.
- Never merge, never push to `Beta`/`main`, never force-push shared branches.
