#!/bin/sh
# Draws the popup, on made-up finds, into a folder: scripts/pictures.sh <folder>
set -eu
cd "$(dirname "$0")/.."
folder=$1
mkdir -p "$folder"
cargo build --quiet
for look in light dark; do
  for scene in low sure deleting freed first; do
    target/debug/headroom --snap "$folder/$scene-$look.png" --scene "$scene" --settle --theme "$look" >"$folder/$scene.log" 2>&1 || { echo "$scene failed"; tail -5 "$folder/$scene.log"; }
  done
done
