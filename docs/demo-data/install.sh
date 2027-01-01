#!/usr/bin/env bash
# Installs the screenshot demo data into the live app store so the app shows
# it alongside real conversations. Run with the app closed; restart the app
# afterwards.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
dest="${XDG_DATA_HOME:-$HOME/.local/share}/maimakterion"
mkdir -p "$dest/conversations"
cp "$here/conversations/"demo-*.json "$dest/conversations/"
cp -r "$here/attachments/." "$dest/conversations/attachments/" 2>/dev/null || true
echo "Demo data installed into $dest."
echo "Open the app to see it. When done, run: $here/remove.sh"