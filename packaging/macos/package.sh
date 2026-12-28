#!/usr/bin/env bash
# Builds EncodeCraft.app for Apple and Intel processors and puts it on a disk image:
#
#   target/dist/EncodeCraft-<version>.dmg
#
# MACOS_SIGN_IDENTITY names a Developer ID for codesign. Without one the app is signed ad hoc: it runs, but macOS asks
# the user to allow it once in System Settings, Privacy & Security.
set -euo pipefail
cd "$(dirname "$0")/../.."
export MACOSX_DEPLOYMENT_TARGET=11.0
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
identity=${MACOS_SIGN_IDENTITY:--}
work=target/macos-package
app=$work/image/EncodeCraft.app
targets=(aarch64-apple-darwin x86_64-apple-darwin)

for target in "${targets[@]}"; do
  cargo build --release --locked -p encodecraft-app --target "$target"
done

rm -rf "$work"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$work/EncodeCraft.iconset" target/dist
binaries=()
for target in "${targets[@]}"; do binaries+=("target/$target/release/encodecraft-app"); done
lipo -create -output "$app/Contents/MacOS/EncodeCraft" "${binaries[@]}"
for size in 16 32 128 256 512; do
  sips -z $size $size packaging/macos/icon.png --out "$work/EncodeCraft.iconset/icon_${size}x$size.png" >/dev/null
  sips -z $((2 * size)) $((2 * size)) packaging/macos/icon.png --out "$work/EncodeCraft.iconset/icon_${size}x$size@2x.png" >/dev/null
done
iconutil -c icns -o "$app/Contents/Resources/EncodeCraft.icns" "$work/EncodeCraft.iconset"
sed "s/@VERSION@/$version/g" packaging/macos/Info.plist.in >"$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"
cp NOTICE LICENSE-MIT LICENSE-APACHE "$app/Contents/Resources/"

xattr -cr "$app"
if [[ $identity == - ]]; then
  codesign --force --sign - "$app"
else
  codesign --force --sign "$identity" --timestamp --options runtime "$app"
fi
codesign --verify --strict --deep "$app"

ln -s /Applications "$work/image/Applications"
image=target/dist/EncodeCraft-$version.dmg
# A busy disk makes hdiutil fail now and then.
for try in 1 2 3 4 5; do
  hdiutil create -srcfolder "$work/image" -volname EncodeCraft -fs HFS+ -format UDZO -ov "$image" && break
  [[ $try == 5 ]] && exit 1
  sleep $((10 * try))
done
ls -lh "$image"
