#!/usr/bin/env bash
# Run from the repository root after building for Apple Silicon.
set -euo pipefail
version=${RELEASE_VERSION:?Set RELEASE_VERSION to MAJOR.MINOR.PATCH}
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || exit 2
binary=target/aarch64-apple-darwin/release/reference-viewer
lipo "$binary" -verify_arch arm64
minimum=$(xmllint --xpath 'string(/installer-gui-script/volume-check/allowed-os-versions/os-version/@min)' packaging/macos/distribution.xml)
built_for=$(xcrun vtool -show-build "$binary" | awk '$1 == "minos" {print $2}')
if [[ -z "$minimum" || "$built_for" != "$minimum" ]]; then
  echo "macOS minimum version mismatch: binary=$built_for installer=$minimum" >&2
  exit 1
fi
mkdir -p target/installers
scratch=$(mktemp -d "$PWD/target/macos.XXXXXXXX")
trap 'rm -rf "$scratch"' EXIT
app="$scratch/payload/Reference Viewer.app"
mkdir -p "$app/Contents/MacOS"
install -m 755 "$binary" "$app/Contents/MacOS/reference-viewer"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>app.reference-viewer.desktop</string>
  <key>CFBundleExecutable</key><string>reference-viewer</string>
  <key>CFBundleName</key><string>Reference Viewer</string>
  <key>CFBundleDisplayName</key><string>参考画像ビューア</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>$minimum</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
# Ad hoc signing is local integrity protection, not Developer ID signing.
codesign --force --sign - "$app"
codesign --verify --strict "$app"
pkgbuild --root "$scratch/payload" --install-location /Applications \
  --identifier app.reference-viewer.desktop --version "$version" "$scratch/viewer.pkg"
output="target/installers/reference-viewer-v$version-macos-arm64.pkg"
productbuild --distribution packaging/macos/distribution.xml --package-path "$scratch" "$output"
pkgutil --payload-files "$output" | grep 'Reference Viewer.app/Contents/MacOS/reference-viewer$'
