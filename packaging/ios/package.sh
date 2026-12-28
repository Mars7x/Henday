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
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$here/../../Cargo.toml" | head -1)
sed "s/PLATFORM/$2/; s/VERSION/$version/" "$here/Info.plist" > "$app/Info.plist"
# The icon, light and dark. What it's called goes in Info.plist.
xcrun actool "$here/Icon.xcassets" --compile "$app" --app-icon AppIcon \
    --platform "$(echo "$2" | tr '[:upper:]' '[:lower:]')" --minimum-deployment-target 15.0 \
    --target-device iphone --target-device ipad \
    --output-partial-info-plist "$3/icon.plist" --errors --warnings
/usr/libexec/PlistBuddy -c "Merge $3/icon.plist" "$app/Info.plist"
rm "$3/icon.plist"
test -f "$app/Assets.car"
plutil -lint "$app/Info.plist"
