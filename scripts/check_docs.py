#!/usr/bin/env python3
"""Check the documents: the size of AGENTS.md, and broken links and section references in Markdown."""

import os
import re
import subprocess
import sys

MAX_LINES, MAX_BYTES = 100, 8 * 1024


def body(text):
    return re.sub(r"^```.*?^```", "", text, flags=re.DOTALL | re.MULTILINE)


def headings(text):
    return re.findall(r"^#+ (.+)$", body(text), re.MULTILINE)


def anchors(text):
    return {re.sub(r"[^\w\- ]", "", h.lower()).replace(" ", "-") for h in headings(text)}


def check(path, text, read):
    found = []
    if os.path.basename(path) == "AGENTS.md":
        lines, size = len(text.splitlines()), len(text.encode())
        if lines > MAX_LINES or size > MAX_BYTES:
            found.append(f"{path}: too large ({lines} lines, {size} bytes)")
    for link in re.findall(r"\]\(([^)\s]+)\)", body(text)):
        if re.match(r"[a-z]+:", link):
            continue
        target, _, anchor = link.partition("#")
        full = os.path.normpath(os.path.join(os.path.dirname(path), target)) if target else path
        dest = text if not target else read(full)
        if dest is None:
            found.append(f"{path}: link target not found: {link}")
        elif anchor and anchor not in anchors(dest):
            found.append(f"{path}: heading not found: {link}")
    # "§6.1" always refers to a section of the design document.
    design = read("docs/design.md")
    numbers = {m.group(1) for h in headings(design or "") if (m := re.match(r"(\d+(?:\.\d+)?)\.? ", h))}
    found += [
        f"{path}: no such section in the design document: §{n}"
        for n in sorted(set(re.findall(r"§(\d+(?:\.\d+)?)", text)) - numbers)
    ]
    return found


def read_file(path):
    if os.path.isdir(path):
        return ""
    if not os.path.exists(path):
        return None
    with open(path, encoding="utf-8", errors="replace") as f:
        return f.read()


def main():
    os.chdir(
        subprocess.run(
            ["git", "rev-parse", "--show-toplevel"], stdout=subprocess.PIPE, text=True, check=True
        ).stdout.strip()
    )
    files = subprocess.run(
        ["git", "ls-files", "-z", "*.md"], stdout=subprocess.PIPE, text=True, check=True
    ).stdout.split("\0")
    found = [f for p in files if p and os.path.exists(p) for f in check(p, read_file(p), read_file)]
    print("\n".join(found) or "No problems found in the documents")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main())
