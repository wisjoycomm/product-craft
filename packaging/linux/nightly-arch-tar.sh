#!/usr/bin/env bash
# Stage the Product Craft Nightly-only handoff for the Arch packager.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
source_tree="$1"
work="$2"
destination="$3"
basename="$4"
stage="$work/$basename"

mkdir -p "$work"
cp -R "$source_tree" "$stage"
mkdir "$stage/bin/.product-craft-nightly"
mv "$stage/bin/product-craft" "$stage/bin/.product-craft-nightly/product-craft"
cp "$here/nightly-arch-launch.sh" "$stage/bin/product-craft"
chmod 755 "$stage/bin/product-craft"
tar -C "$work" -czf "$destination/$basename.tar.gz" "$basename"
echo "wrote $destination/$basename.tar.gz"
