# ADR-0013: Build environment (Podman dev container) and CI

- Status: Accepted
- Date: 2026-12-10

## Context

Development happens on macOS (Apple Silicon). The Linux crates (Wayland, PipeWire,
uinput) cannot be built natively there. The owner has standardised on **Podman**, not
Docker. Runtime target: CachyOS x86_64.

## Decision

### Local (developers and agents)
- `dev/Containerfile`: `rust:1-trixie` plus the -dev packages for wayland, xkbcommon,
  pipewire/spa, clang (bindgen), dbus, udev, and tesseract (for OCR tests) and xvfb
  (for X11 tests). Runs on arm64 under the Podman machine.
  (`archlinux` has no official arm64 image. Debian is used locally for compile/test only.)
- `scripts/dev.sh check` runs `cargo fmt --check`, `cargo clippy --workspace
  --all-targets --locked -D warnings` and `cargo test --workspace --locked`.
  `scripts/dev.sh <cmd>` runs any command. Cargo registry caches live in named Podman
  volumes. The container target dir is `target-container/` (git-ignored), kept separate
  from any host `target/`.
- No host Rust toolchain is required.
- X11 integration tests run against **Xvfb** in the container (`xvfb-run`). This covers
  EWMH/grab/XTEST/selection logic. Layer-shell/PipeWire tests are `#[ignore]`d unless
  `EUI_LIVE_TESTS=1`. Those run on the owner's CachyOS machine.

### CI (GitHub Actions)
- `.github/workflows/ci.yml`: on PRs to `Beta`/`main` and pushes to `Beta`. Container
  `archlinux:latest` (x86_64, closest to CachyOS). Installs `base-devel rust clang
  wayland libxkbcommon pipewire dbus tesseract tesseract-data-eng xorg-server-xvfb`,
  then runs the same three commands. Uses `Swatinem/rust-cache`.
- **Release build workflow** for CachyOS (artifact: tarball + PKGBUILD, later AppImage)
  is deferred until the owner calls for a testing milestone (backlog T-REL).

## Consequences
- Local builds on arm64 and CI on x86_64 catch architecture assumptions early.
- The first `scripts/dev.sh check` run is slow (crate download + build). Later runs are incremental.
