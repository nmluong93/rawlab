#!/usr/bin/env bash
# Build rawlab.app and a DMG for Apple silicon. macOS only (uses sips, iconutil, codesign,
# hdiutil). The app is ad-hoc signed; there is no Developer ID signature or notarization yet.
#
#   tools/macos/bundle.sh             # build target/macos/rawlab.app and the DMG
#   tools/macos/bundle.sh --install   # also copy rawlab.app into /Applications
#
# The workspace version in Cargo.toml becomes the app version and the DMG name
# (rawlab-<version>-arm64.dmg), which the Homebrew cask in Casks/rawlab.rb downloads.
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"

install=false
for arg in "$@"; do
  case "$arg" in
    --install) install=true ;;
    *) echo "unknown option: $arg" >&2; exit 2 ;;
  esac
done

[[ "$(uname -s)" == Darwin ]] || { echo "bundle.sh runs on macOS only" >&2; exit 1; }

version="$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml)"
[[ -n "$version" ]] || { echo "workspace version not found in Cargo.toml" >&2; exit 1; }

target=aarch64-apple-darwin
out="target/macos"
app="$out/rawlab.app"
dmg="$out/rawlab-$version-arm64.dmg"

echo "Building rawlab $version for $target"
cargo build --release --locked -p rawlab-app --target "$target"

rm -rf "$out"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "target/$target/release/rawlab" "$app/Contents/MacOS/rawlab"
sed "s/@VERSION@/$version/g" packaging/macos/Info.plist > "$app/Contents/Info.plist"
printf 'APPL????' > "$app/Contents/PkgInfo"

# Icon: one 1024 px PNG scaled into the sizes macOS asks for.
iconset="$out/rawlab.iconset"
mkdir -p "$iconset"
for size in 16 32 128 256 512; do
  sips -z "$size" "$size" packaging/macos/icon.png --out "$iconset/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -z "$double" "$double" packaging/macos/icon.png --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/rawlab.icns"
rm -rf "$iconset"

# Ad-hoc signature ("-"): Apple silicon refuses to run unsigned code, and a sealed bundle
# lets macOS tell when its files were changed.
codesign --force --sign - --timestamp=none "$app"
codesign --verify --strict "$app"

# DMG with the app and a link to /Applications, so it installs by drag and drop.
staging="$out/dmg"
mkdir -p "$staging"
cp -R "$app" "$staging/"
ln -s /Applications "$staging/Applications"
hdiutil create -quiet -volname "rawlab $version" -srcfolder "$staging" -fs HFS+ -format UDZO -ov "$dmg"
rm -rf "$staging"

echo "Built $app"
echo "Built $dmg"

if $install; then
  # A locally built app carries no quarantine flag, so Gatekeeper lets it open.
  rm -rf /Applications/rawlab.app
  cp -R "$app" /Applications/
  echo "Installed /Applications/rawlab.app"
fi
