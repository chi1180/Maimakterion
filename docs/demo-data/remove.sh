#!/usr/bin/env bash
# Removes the screenshot demo conversations from the live app store.
set -euo pipefail
dest="${XDG_DATA_HOME:-$HOME/.local/share}/maimakterion/conversations"
rm -f "$dest"/demo-*.json
for dir in "$dest"/attachments/demo-*; do
    [ -d "$dir" ] && rm -rf "$dir"
done
echo "Demo data removed."