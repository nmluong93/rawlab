#!/usr/bin/env bash
# Start a release: set the version in Cargo.toml, Cargo.lock and the Homebrew cask, on a new
# branch. Merging that branch's pull request publishes the GitHub Release (release.yml).
#
#   tools/release.sh 0.2.0
set -euo pipefail

version="${1:-}"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "usage: tools/release.sh X.Y.Z" >&2; exit 2; }

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

git diff --quiet && git diff --cached --quiet || { echo "commit or stash your changes first" >&2; exit 1; }

git switch -c "release/v$version"
# Only the [workspace.package] version line; dependency versions are left alone.
perl -0pi -e 's/(\[workspace\.package\]\nversion = ")[^"]*"/${1}'"$version"'"/' Cargo.toml
perl -pi -e 's/^(\s*version ")[^"]*"/${1}'"$version"'"/' Casks/rawlab.rb
cargo update --workspace --offline >/dev/null
git commit -am "Release v$version"

echo "Branch release/v$version is ready. Push it and open a pull request:"
echo "  git push -u origin release/v$version"
