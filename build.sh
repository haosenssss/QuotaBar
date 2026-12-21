#!/bin/bash
# ./build.sh builds QuotaBar and installs it in /Applications
set -euo pipefail
cd "$(dirname "$0")"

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
/usr/bin/strip -S -x "$app/Contents/MacOS/QuotaBar"
/usr/bin/strip -S -x "$app/Contents/MacOS/quotabar-core"
cp -R Fonts "$app/Contents/Resources/"

cat > "$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>local.quotabar</string>
  <key>CFBundleName</key><string>QuotaBar</string>
  <key>CFBundleExecutable</key><string>QuotaBar</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.1.0</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>LSUIElement</key><true/>
  <key>ATSApplicationFontsPath</key><string>Fonts</string>
</dict></plist>
PLIST

# Sign nested executable before the app bundle; fall back to ad hoc if no identity exists.
identity=$(security find-identity -v -p codesigning | awk '$2 ~ /^[0-9A-F]{40}$/ {print $2; exit}')
codesign --force --sign "${identity:--}" "$app/Contents/MacOS/quotabar-core"
codesign --force --sign "${identity:--}" "$app"
codesign --verify --strict "$app"

target="/Applications/QuotaBar.app"
pkill -x QuotaBar || true
for _ in $(seq 50); do pgrep -x QuotaBar >/dev/null || break; sleep 0.1; done
rm -rf "$target"
ditto "$app" "$target"
echo "Installed $target"
