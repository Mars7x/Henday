#!/bin/sh
# Puts the built program into an app: package.sh TARGET PLATFORM FOLDER, such as
# package.sh aarch64-apple-ios iPhoneOS out
set -eu
here=$(cd "$(dirname "$0")" && pwd)
app="$3/Henday.app"
rm -rf "$app"
mkdir -p "$app"
cp "$here/../../target/$1/release/henday" "$app/henday"
strip -x "$app/henday"
cp "$here"/AppIcon*.png "$app"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$here/../../Cargo.toml" | head -1)
sed "s/PLATFORM/$2/; s/VERSION/$version/" "$here/Info.plist" > "$app/Info.plist"
plutil -lint "$app/Info.plist"
