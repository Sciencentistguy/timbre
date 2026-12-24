#!/bin/zsh
# Builds the Rust library, then runs a SwiftPM command, e.g. `scripts/swiftpm.sh build`, with or without Xcode installed.
set -euo pipefail
cd "${0:A:h}/.."

if (( ! $+commands[cargo] )); then
    echo "Timbre needs Cargo: see https://rustup.rs" >&2
    exit 1
fi

target=${$(uname -m)/arm64/aarch64}-apple-darwin
cargo build --release --quiet --locked --target $target \
    --manifest-path Sources/CEngine/Cargo.toml --target-dir .build/cargo
# SwiftPM does not notice when the library changes, so remove whatever was linked with an older one.
find .build -type f -name Timbre ! -newer .build/cargo/$target/release/libtimbre_engine.a -exec rm -f {} +

command=$1
shift
flags=()
# SwiftPM's default build system needs Xcode.
[[ $(xcode-select -p) == */CommandLineTools ]] && flags+=(--build-system native)
exec swift $command $flags $@
