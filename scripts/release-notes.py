#!/usr/bin/env python3
"""Writes what a release's page on GitHub says: what CHANGELOG.md has for it, then
how to install it. Fails if the changelog has nothing for it.

    scripts/release-notes.py v2026.12.27
"""

import pathlib
import re
import sys

APP = "Henday"

tag = sys.argv[1]
changelog = pathlib.Path(__file__).parent.parent / "CHANGELOG.md"
parts = re.split(r"^## (.+)$", changelog.read_text(), flags=re.M)
sections = dict(zip(parts[1::2], parts[2::2]))
changes = sections.get(tag.removeprefix("v"), "").strip()
if not changes:
    sys.exit(f"CHANGELOG.md has nothing for {tag}")
# GitHub keeps line breaks on a release's page, so each item goes on one line.
changes = re.sub(r"\n +(?=\S)", " ", changes)

file = APP.lower()
print(f"""## What's new

{changes}

## Install

Download the one for your computer and open it:

- `{file}-x86_64.flatpak` for most PCs (Intel and AMD)
- `{file}-aarch64.flatpak` for 64-bit ARM computers

Or, from a terminal:

```sh
flatpak install --user {file}-$(uname -m).flatpak
```

What it runs on comes from Flathub, which is added if it isn't there. Earlier changes are in the \
[changelog](https://github.com/Mars7x/{APP}/blob/{tag}/CHANGELOG.md).""")
