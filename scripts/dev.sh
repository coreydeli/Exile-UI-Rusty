#!/usr/bin/env bash
# Run a command inside the Exile-UI-Rusty dev container (Podman).
#   scripts/dev.sh check     -> fmt --check + clippy -D warnings + tests (what CI runs)
#   scripts/dev.sh <cmd...>  -> run arbitrary command, e.g. scripts/dev.sh cargo test -p eui-core
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
IMAGE="exile-ui-dev:latest"
ENGINE="${CONTAINER_ENGINE:-podman}"

if ! "$ENGINE" image exists "$IMAGE" 2>/dev/null; then
  "$ENGINE" build -t "$IMAGE" -f "$ROOT/dev/Containerfile" "$ROOT/dev"
fi

if [[ "${1:-}" == "check" ]]; then
  set -- bash -c 'cargo fmt --all -- --check && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked'
fi

exec "$ENGINE" run --rm -i --init \
  -v "$ROOT:/work:Z" \
  -v exile-ui-cargo-registry:/usr/local/cargo/registry \
  -v exile-ui-cargo-git:/usr/local/cargo/git \
  -v exile-ui-rustup:/usr/local/rustup \
  -w /work "$IMAGE" "$@"
