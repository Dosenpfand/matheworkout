#!/bin/sh
# Makes the pictures of link previews, assets/static/img/share*.png. Needs Chrome.
set -eu
cd "$(dirname "$0")"
for name in share share-duel; do
  "${CHROME:-google-chrome-stable}" --headless --hide-scrollbars --allow-file-access-from-files \
    --window-size=1200,630 --screenshot="$PWD/../../assets/static/img/$name.png" "file://$PWD/$name.html"
done
