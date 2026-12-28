#!/usr/bin/env bash
# Build `gw` and the `level` viewer for Linux machines with an older glibc
# (2.35 and newer: Debian 12 and 13, Ubuntu 22.04 and 24.04) into
# target/linux-portable/, with a PIN file naming the commit.
#
# Needs zig on PATH and cargo-zigbuild (`cargo install --locked cargo-zigbuild`).
# The viewer's audio crate asks the linker for PulseAudio although nothing in
# the finished binary uses it (`--as-needed` drops it), so the link is pointed
# at the build machine's copies of those two libraries.
#
# On the machine: `gw level PLAN OUT.glb` and `level PLAN --reach` need nothing
# more. `level PLAN --tour DIR` needs libvulkan1 and mesa-vulkan-drivers, and
# renders on the CPU through lavapipe when there is no GPU.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
glibc="${GW_GLIBC:-2.35}"
target="x86_64-unknown-linux-gnu.$glibc"
out="$root/target/linux-portable"
link="$root/target/linux-portable-link"
mkdir -p "$out" "$link"
for lib in libpulse-simple.so.0 libpulse.so.0; do
  ln -sf "/usr/lib/x86_64-linux-gnu/$lib" "$link/$lib"
done
export CARGO_INCREMENTAL=0 RUSTFLAGS="-L $link"
(cd "$root" && cargo zigbuild --locked --release -j "${JOBS:-4}" -p gw --target "$target")
(cd "$root/tools/world-viewer" && cargo zigbuild --locked --release -j "${JOBS:-4}" \
  --target-dir target --bin level --target "$target")
cp "$root/target/x86_64-unknown-linux-gnu/release/gw" "$out/gw"
cp "$root/tools/world-viewer/target/x86_64-unknown-linux-gnu/release/level" "$out/level"
{
  git -C "$root" log -1 --format='%h %s'
  echo "glibc $glibc or newer; built $(date '+%Y-%m-%d %H:%M')"
} > "$out/PIN"
for b in "$out/gw" "$out/level"; do
  need=$(objdump -T "$b" | grep -o 'GLIBC_[0-9.]*' | sort -Vu | tail -1)
  echo "$(basename "$b"): needs $need"
done
cat "$out/PIN"
