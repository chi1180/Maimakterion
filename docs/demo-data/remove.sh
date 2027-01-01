#!/usr/bin/env bash
# Removes the screenshot demo conversations from the live app store.
set -euo pipefail
dest="${XDG_DATA_HOME:-$HOME/.local/share}/maimakterion/conversations"
rm -f "$dest"/demo-rich-rendering.json "$dest"/demo-attachments.json \
      "$dest"/demo-planning.json "$dest"/demo-euler.json \
      "$dest"/demo-borrow.json "$dest"/demo-sky.json
rm -rf "$dest/attachments/demo-attachments"
echo "Demo data removed."