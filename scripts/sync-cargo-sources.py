#!/usr/bin/env python3
"""Bring packaging/flatpak/cargo-sources.json in line with Cargo.lock.

The Flatpak builds offline (`cargo --offline --locked`), so it needs every
crates.io package in Cargo.lock as a source, in the format of
flatpak-builder-tools' flatpak-cargo-generator.py: the crate's archive with
its sha256 (Cargo.lock's checksum) and an inline `.cargo-checksum.json`.
This writes exactly that set, keeping entries already there and the final
cargo `config` entry, and prints what it added and removed.

Run from the repository's root:

    python3 scripts/sync-cargo-sources.py

It needs nothing beyond Python 3.11 (for tomllib) and no network.
"""

import json
import sys
import tomllib

LOCK = "Cargo.lock"
SOURCES = "packaging/flatpak/cargo-sources.json"
VENDOR = "cargo/vendor/"


def main() -> None:
    with open(LOCK, "rb") as lock:
        packages = tomllib.load(lock)["package"]
    wanted = {}
    for package in packages:
        source = package.get("source", "")
        if source.startswith("registry+"):
            key = f"{package['name']}-{package['version']}"
            wanted[key] = (package["name"], package["checksum"])
        elif source:
            sys.exit(f"{package['name']}: a {source} source isn't handled")

    with open(SOURCES) as file:
        entries = json.load(file)
    config = [entry for entry in entries if entry.get("dest") == "cargo"]
    present = {}
    for entry in entries:
        dest = entry.get("dest", "")
        if dest.startswith(VENDOR):
            present.setdefault(dest[len(VENDOR):], []).append(entry)

    out = []
    for key in sorted(wanted):
        if key in present:
            out += present[key]
            continue
        name, sha = wanted[key]
        out.append({
            "type": "archive",
            "archive-type": "tar-gzip",
            "url": f"https://static.crates.io/crates/{name}/{key}.crate",
            "sha256": sha,
            "dest": f"{VENDOR}{key}",
        })
        out.append({
            "type": "inline",
            "contents": json.dumps({"package": sha, "files": {}}),
            "dest": f"{VENDOR}{key}",
            "dest-filename": ".cargo-checksum.json",
        })

    with open(SOURCES, "w") as file:
        json.dump(out + config, file, indent=4)
        file.write("\n")
    print("added:", ", ".join(sorted(set(wanted) - set(present))) or "nothing")
    print("removed:", ", ".join(sorted(set(present) - set(wanted))) or "nothing")


if __name__ == "__main__":
    main()
