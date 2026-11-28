#!/usr/bin/env bash
# Builds the installable site and publishes it to the gh-pages branch of the
# origin remote (GitHub Pages), as a single commit replacing the previous one.
# Usage: tools/deploy_pages.sh
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
python3 "$root/tools/build_web.py"
site="$root/dist/site"
touch "$site/.nojekyll"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cp -r "$site"/. "$tmp"
rev=$(git -C "$root" rev-parse --short HEAD)
cd "$tmp"
git init -q -b gh-pages
git add -A
git -c user.name="$(git -C "$root" config user.name)" -c user.email="$(git -C "$root" config user.email)" \
	commit -q -m "Deploy $rev"
git push -q -f "$(git -C "$root" remote get-url origin)" gh-pages
echo "deployed $rev"
