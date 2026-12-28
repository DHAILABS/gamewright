#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
if [[ ! -s captures/tavern/voice49.pcm || ! -s captures/tavern/production.json ]]; then
    bash games/tavern/prepare.sh
fi
CARGO_INCREMENTAL=0 cargo run --config 'profile.dev.package.world-viewer.opt-level=2' -j2 --locked --offline --manifest-path tools/world-viewer/Cargo.toml --example tavern -- "$@"
