#!/bin/bash
# Sourced by setup and validation. Change these pins together with CI checks.
OPENSPEC_VERSION=1.11.0
ACTIONLINT_VERSION=1.7.11
OKF_VERSION=0.2.7
RUST_DEV_VERSION=1.97.1
RUST_MIN_VERSION=1.97.0
export OPENSPEC_VERSION ACTIONLINT_VERSION OKF_VERSION RUST_DEV_VERSION RUST_MIN_VERSION

select_rust_toolchain() {
  local version=$1 cargo_path
  cargo_path=$(rustup which --toolchain "$version" cargo) || return
  # Cargo must also find rustc, rustfmt and Clippy ahead of system copies.
  export PATH="${cargo_path%/*}:$PATH"
  export RUSTUP_TOOLCHAIN="$version"
}
