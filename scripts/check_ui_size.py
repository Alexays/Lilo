#!/usr/bin/env python3
"""Fail when the built interface (build/chrome-ui) is over its size budgets, before it slows launches down."""
import os, re, sys

root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
dist = os.path.join(root, "build", "chrome-ui")

# Six locales fit the base budgets. Each other one adds deferred message and emoji catalogs, and its registration to
# the first frame.
catalogs = os.listdir(os.path.join(root, "lilo-ui", "src", "lib", "i18n", "locales"))
others = max(0, sum(name.endswith(".json") for name in catalogs) - 6)
max_total = 2_043_832 + others * 280_000
# What loads before the first frame, which every launch parses: grow it only for what that frame shows.
max_first_frame = 584_200 + others * 128

sizes = {}
for folder, _, names in os.walk(dist):
    for name in names:
        path = os.path.join(folder, name)
        sizes[os.path.relpath(path, dist)] = os.path.getsize(path)
if "index.html" not in sizes:
    sys.exit(f"error: {dist} has no index.html: run make ui-build")

total = sum(sizes.values())
if total > max_total:
    sys.exit(f"error: the interface is {total:,} bytes; its budget is {max_total:,}")

# index.html and what it references: the entry script, the chunks it preloads, the stylesheets.
with open(os.path.join(dist, "index.html"), encoding="utf-8") as file:
    first_frame = ["index.html"] + re.findall(r'(?:src|href)="\./([^"]+)"', file.read())
first = sum(sizes.get(path, 0) for path in first_frame)
if first > max_first_frame:
    sys.exit(f"error: the first frame loads {first:,} bytes ({', '.join(first_frame)}); its budget is {max_first_frame:,}")

print(f"Interface: {len(sizes)} files, {total:,} bytes, {first:,} before the first frame")
