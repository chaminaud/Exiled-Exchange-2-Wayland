#!/usr/bin/env bash
# Build the upstream EE2 Vue renderer (unchanged) into ./renderer/dist.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
UP="$ROOT/upstream"
[ -f "$UP/renderer/package.json" ] || git -C "$ROOT" submodule update --init upstream

cd "$UP/renderer"
npm ci
npx vite build --outDir "$ROOT/renderer/dist" --emptyOutDir

# keep UPSTREAM_VERSION in sync with the renderer we ship
VER=$(sed -n 's/^  "version": "\(.*\)",/\1/p' "$UP/main/package.json")
sed -i "s/^pub const UPSTREAM_VERSION: &str = \".*\";/pub const UPSTREAM_VERSION: \&str = \"$VER\";/" "$ROOT/src/server.rs"
echo "renderer $VER built into $ROOT/renderer/dist"
