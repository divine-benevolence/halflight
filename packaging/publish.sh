#!/usr/bin/env bash
# Points the package managers at a release and commits that to main.
#     packaging/publish.sh 0.1.0 <folder with the downloads>
set -euo pipefail
version=$1
folder=$(realpath "$2")

git fetch origin main
git checkout -B main origin/main
python3 packaging/update.py "$version" "$folder"
if git diff --quiet; then exit 0; fi
git config user.name "github-actions[bot]"
git config user.email "41898282+github-actions[bot]@users.noreply.github.com"
git commit -am "Point the package managers at $version"
git push origin main
