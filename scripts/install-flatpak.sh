#!/bin/sh
# Builds Henday's Flatpak from this checkout and installs it for the current
# user. Fetches Skaera (the UI toolkit) beside this checkout the first time,
# and Flathub's builder if it isn't installed. Rust and everything else come
# from the Flatpak SDK, so the computer needs only flatpak and git.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)

skaera=$(dirname "$root")/skaera
if [ ! -d "$skaera" ]; then
    echo "Fetching Skaera, Henday's UI toolkit, into $skaera"
    git clone --depth 1 https://github.com/Mars7x/skaera "$skaera"
fi

flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
if ! flatpak info org.flatpak.Builder >/dev/null 2>&1; then
    flatpak install --user --noninteractive flathub org.flatpak.Builder
fi

# Workaround: without rofiles-fuse, whose fusermount fails inside the builder on
# Ubuntu. It only guards the builder's cache, which one module hardly needs.
flatpak run org.flatpak.Builder --user --install --force-clean --disable-rofiles-fuse \
    --state-dir="$root/target/flatpak-state" --install-deps-from=flathub \
    "$root/target/flatpak-build" "$root/packaging/flatpak/io.github.Mars7x.Henday.yml"
echo "Installed Henday. Open it from the app grid, or: flatpak run io.github.Mars7x.Henday"
