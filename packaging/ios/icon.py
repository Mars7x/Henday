#!/usr/bin/env python3
"""Draws the app's icon for iOS, which wants it square and filled to its edges, from the
one in data/icons: packaging/ios/icon.py. Needs GdkPixbuf with its SVG loader."""

import pathlib
import re

import gi

gi.require_version("GdkPixbuf", "2.0")
from gi.repository import GdkPixbuf

here = pathlib.Path(__file__).parent
own = here / "../../data/icons/hicolor/scalable/apps/io.github.Mars7x.Henday.svg"
inside = re.search(r"<svg[^>]*>(.*)</svg>", own.read_text(), re.S).group(1)
square = f"""<svg xmlns="http://www.w3.org/2000/svg" width="180" height="180" viewBox="0 0 128 128">
<defs><linearGradient id="page" x1="0" y1="0" x2="0" y2="1">
<stop offset="0" stop-color="#fdf6ec"/><stop offset="1" stop-color="#f3e3cf"/>
</linearGradient></defs>
<rect width="128" height="128" fill="url(#page)"/>
<g transform="translate(64 65) scale(.82) translate(-64 -64)">{inside}</g></svg>"""
for name, size in [("AppIcon60x60@2x", 120), ("AppIcon60x60@3x", 180)]:
    loader = GdkPixbuf.PixbufLoader.new_with_type("svg")
    loader.set_size(size, size)
    loader.write(square.encode())
    loader.close()
    loader.get_pixbuf().savev(str(here / f"{name}.png"), "png", [], [])
