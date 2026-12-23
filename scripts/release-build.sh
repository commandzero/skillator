#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/tools-versions.sh
tag=${1:?Usage: scripts/release-build.sh TAG TARGET}
target=${2:?Missing target}
bash scripts/release-notes-generate.sh "$tag" >/dev/null

select_rust_toolchain "$RUST_DEV_VERSION"
host=$(rustc -vV | sed -n 's/^host: //p')
case "$target:$host" in
  aarch64-apple-darwin:aarch64-apple-darwin) ;;
  x86_64-unknown-linux-gnu:x86_64-unknown-linux-gnu) ;;
  aarch64-unknown-linux-gnu:aarch64-unknown-linux-gnu) ;;
  *) echo "Release target $target requires a matching supported host (found $host)" >&2; exit 1 ;;
esac
export MACOSX_DEPLOYMENT_TARGET=14.0
RUST_TOOLCHAIN="$RUST_DEV_VERSION" bash scripts/preflight.sh test

target_dir=${CARGO_TARGET_DIR:-target}
# Encode separate arguments so paths containing spaces stay intact.
rustflags=$(printf '%s\037%s\037%s' \
  "--remap-path-prefix=$PWD=." \
  "--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo" \
  "--remap-path-prefix=$(rustc --print sysroot)=/rustc")
CARGO_ENCODED_RUSTFLAGS="$rustflags" \
  cargo build --release --locked --target "$target" --target-dir "$target_dir"
bash scripts/release-package.sh "$tag" "$target" "$target_dir/$target/release/skillator"
