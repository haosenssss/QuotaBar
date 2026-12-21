#!/bin/bash
# ./build.sh            builds QuotaBar and installs it in /Applications
# ./build.sh --package  builds dist/QuotaBar-<version>-<arch>.zip for a release instead
set -euo pipefail
cd "$(dirname "$0")"

version="0.2.0"
mode="${1:-install}"
case "$mode" in
  install | --package) ;;
  *) echo "usage: ./build.sh [--package]" >&2; exit 2 ;;
esac

# The query engine for API key sources: a pinned release, checked before every build.
engine_version="1.62.0"
case "$(uname -m)" in
  arm64) engine_arch=aarch64; engine_sha=035d619bc7c552ef9e3c8acd78db16d57f25d8fff2e0570fc9882e3bbabf9547 ;;
  x86_64) engine_arch=x86_64; engine_sha=4b40e4c3bd05f4cf31d44b7ffcf40a06250683a95218c09b567d10ed6dae7294 ;;
  *) echo "Unsupported processor: $(uname -m)" >&2; exit 1 ;;
esac
engine=".engine/ai-usagebar-$engine_version-$engine_arch"
if [ ! -f "$engine" ]; then
  mkdir -p .engine
  curl -fsSL -o "$engine.part" \
    "https://github.com/akitaonrails/ai-usagebar/releases/download/v$engine_version/ai-usagebar-macos-$engine_arch"
  mv "$engine.part" "$engine"
fi
if ! echo "$engine_sha  $engine" | shasum -a 256 --check --status; then
  echo "Checksum mismatch: $engine. Delete it and build again." >&2
  exit 1
fi

# Keeps the home folder of whoever builds this out of the program.
export RUSTFLAGS="--remap-path-prefix=$HOME=/build"
cargo build --manifest-path core/Cargo.toml --release
swift build -c release

core_bin="core/target/release/quotabar-core"
app_bin="$(swift build -c release --show-bin-path)/QuotaBar"

# Build outside Desktop so iCloud attributes do not block code signing.
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app="$work/QuotaBar.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"

cp "$app_bin" "$app/Contents/MacOS/QuotaBar"
cp "$core_bin" "$app/Contents/MacOS/quotabar-core"
cp "$engine" "$app/Contents/MacOS/ai-usagebar"
chmod 755 "$app/Contents/MacOS/ai-usagebar"
cp -R Licenses "$app/Contents/Resources/"
cp Icon/AppIcon.icns "$app/Contents/Resources/"
/usr/bin/strip -S -x "$app/Contents/MacOS/QuotaBar"
/usr/bin/strip -S -x "$app/Contents/MacOS/quotabar-core"
cp -R Fonts "$app/Contents/Resources/"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>local.quotabar</string>
  <key>CFBundleName</key><string>QuotaBar</string>
  <key>CFBundleExecutable</key><string>QuotaBar</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>LSUIElement</key><true/>
  <key>ATSApplicationFontsPath</key><string>Fonts</string>
</dict></plist>
PLIST

# Sign nested executables before the app bundle; fall back to ad hoc if no identity exists.
# A release is always ad hoc: a personal certificate would publish its owner's name.
identity=""
if [ "$mode" = install ]; then
  identity=$(security find-identity -v -p codesigning | awk '$2 ~ /^[0-9A-F]{40}$/ {print $2; exit}')
fi
codesign --force --sign "${identity:--}" "$app/Contents/MacOS/ai-usagebar"
codesign --force --sign "${identity:--}" "$app/Contents/MacOS/quotabar-core"
codesign --force --sign "${identity:--}" "$app"
codesign --verify --strict "$app"

if [ "$mode" = --package ]; then
  if grep -rqF "$HOME/" "$app/Contents/MacOS/QuotaBar" "$app/Contents/MacOS/quotabar-core"; then
    echo "The program contains paths from this home folder." >&2
    exit 1
  fi
  mkdir -p dist
  archive="QuotaBar-$version-$(uname -m).zip"
  rm -f "dist/$archive" "dist/$archive.sha256"
  ditto -c -k --norsrc --keepParent "$app" "dist/$archive"
  (cd dist && shasum -a 256 "$archive" > "$archive.sha256")
  echo "Packaged dist/$archive"
  exit 0
fi

target="/Applications/QuotaBar.app"
pkill -x QuotaBar || true
for _ in $(seq 50); do pgrep -x QuotaBar >/dev/null || break; sleep 0.1; done
rm -rf "$target"
ditto "$app" "$target"
echo "Installed $target"
