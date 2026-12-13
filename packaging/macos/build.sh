#!/usr/bin/env bash
# Builds mtzdVoxel.app, a .dmg around it (for installing) and a .zip of it
# next to the .dmg (what the auto-updater downloads). On macOS: needs
# iconutil, hdiutil, codesign and ditto.
#
#   packaging/macos/build.sh BINARY OUT.dmg [VERSION] [BUILD]
#
# BINARY is a (universal) mtzd-voxel executable. The app is ad-hoc signed,
# not notarized: on first launch macOS asks to confirm it (see README).
set -euo pipefail

bin=${1:?binary}
dmg=${2:?output .dmg}
here=$(cd "$(dirname "$0")" && pwd)
version=${3:-$(sed -n 's/^version = "\(.*\)"/\1/p' "$here/../../Cargo.toml" | head -1)}
build=${4:-$version}

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app="$work/mtzdVoxel.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"

cp "$bin" "$app/Contents/MacOS/mtzd-voxel"
chmod +x "$app/Contents/MacOS/mtzd-voxel"
sed -e "s/@VERSION@/$version/" -e "s/@BUILD@/$build/" "$here/Info.plist" > "$app/Contents/Info.plist"
printf 'APPL????' > "$app/Contents/PkgInfo"

# The icon, rendered from logo.svg by the app itself.
"$bin" --write-iconset "$work/AppIcon.iconset"
iconutil -c icns -o "$app/Contents/Resources/AppIcon.icns" "$work/AppIcon.iconset"

# Apple Silicon refuses unsigned code; an ad-hoc signature is enough to run.
codesign --force --deep --sign - "$app"
codesign --verify --deep --strict "$app"

# The disk image: the app and a link to drag it into Applications.
stage="$work/dmg"
mkdir "$stage"
cp -R "$app" "$stage/"
ln -s /Applications "$stage/Applications"
mkdir -p "$(dirname "$dmg")"
rm -f "$dmg"
hdiutil create -volname mtzdVoxel -srcfolder "$stage" -fs HFS+ -format UDZO -ov "$dmg" >/dev/null

# The updater's zip: ditto keeps modes and symlinks; no resource forks.
zip="${dmg%.dmg}.zip"
rm -f "$zip"
ditto -c -k --norsrc --keepParent "$app" "$zip"
echo "built $dmg and $zip ($version, $build)"
