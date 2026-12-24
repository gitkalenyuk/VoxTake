#!/usr/bin/env bash
# Verify the actual mounted delivery image on a macOS runner. Never install or launch it.
set -euo pipefail

image=${1:?Supply the path to the DMG}
case "${2:?Supply the Rust target triple}" in
  aarch64-apple-darwin) arch=arm64 ;;
  x86_64-apple-darwin) arch=x86_64 ;;
  *) echo 'Unknown Mac target' >&2; exit 1 ;;
esac
version=${3:?Supply the expected version}
[[ -f "$image" && "$(uname -s)" == Darwin ]]
hdiutil verify "$image"
mount_dir=$(mktemp -d "${TMPDIR:-/tmp}/voxtake-dmg.XXXXXX")
cleanup() {
  hdiutil detach "$mount_dir" >/dev/null || true
  rmdir "$mount_dir" 2>/dev/null || true
}
trap cleanup EXIT
hdiutil attach -nobrowse -readonly -mountpoint "$mount_dir" "$image"
bundle="$mount_dir/VoxTake.app"
plist="$bundle/Contents/Info.plist"
key() { /usr/libexec/PlistBuddy -c "Print :$1" "$plist"; }

plutil -lint "$plist"
[[ "$(key CFBundleIdentifier)" == 'app.voxtake.desktop' ]]
[[ "$(key CFBundleShortVersionString)" == "$version" ]]
[[ -n "$(key NSMicrophoneUsageDescription)" ]]
[[ "$(key LSMinimumSystemVersion)" =~ ^11\.0(\.0)?$ ]]
[[ -d "$mount_dir/Applications" || -L "$mount_dir/Applications" ]]
for doc in LICENSE THIRD_PARTY.txt; do
  cmp "$doc" "$bundle/Contents/Resources/$doc"
done
binary="$bundle/Contents/MacOS/$(key CFBundleExecutable)"
[[ -x "$binary" && "$(lipo -archs "$binary")" == "$arch" ]]
file "$binary"
min_os=$(otool -l "$binary" | awk '$1 == "cmd" {build=($2 == "LC_BUILD_VERSION")} build && $1 == "minos" {print $2}')
echo "Mach-O deployment target: $min_os"
[[ "$min_os" =~ ^11[.]0([.]0)?$ ]]
codesign --verify --deep --strict --verbose=2 "$bundle"
codesign -dvv "$bundle" 2>&1 | grep -E '^(Identifier|Signature|TeamIdentifier)='
deps=$(otool -L "$binary")
echo "$deps"
grep -Fq '/Metal.framework/' <<< "$deps"
if grep -E '[[:space:]](/Users/|/opt/homebrew/|/usr/local/|/private/tmp/)' <<< "$deps"; then
  echo 'Application depends on a path on the build host.' >&2
  exit 1
fi
echo "Validated VoxTake $version ($arch), macOS $(key LSMinimumSystemVersion)+ with microphone description, licenses and bundle signature."
shasum -a 256 "$image"
