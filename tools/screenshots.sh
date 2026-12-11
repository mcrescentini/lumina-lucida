#!/bin/sh
# Regenerates the README screenshots (docs/screenshots/{it,en}-*.jpg) without a window or display:
# the real UI is rendered off screen with egui_kittest + wgpu on a demo folder made from the CC0
# RAW samples in target/corpus (see docs/roadmaps/STATO.md for how they were downloaded).
set -eu
cd "$(dirname "$0")/.."
DEMO=/tmp/LucidaDemo
OUT="$(pwd)/docs/screenshots"
mkdir -p "$OUT"
LUCIDA_DEMO=$DEMO cargo test -q --release -p lucida make_demo_folder
LUCIDA_DEMO=$DEMO LUCIDA_SHOTS="$OUT" cargo test -q --release -p lucida readme_screenshots
for f in "$OUT"/*.png; do
    sips -Z 1600 -s format jpeg -s formatOptions 82 "$f" --out "${f%.png}.jpg" >/dev/null
    rm -f "$f"
done
ls "$OUT"
