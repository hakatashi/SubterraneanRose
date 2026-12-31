#!/usr/bin/env python3
"""Check that .tool-versions (used by asdf) and package.json (used by pnpm and CI) name the same pnpm version."""

import json
import re
import sys
from pathlib import Path


def check(tool_versions, package):
    lines = [line.split("#")[0].split() for line in tool_versions.splitlines()]
    tools = {words[0]: words[1:] for words in lines if words}
    found = [
        f".tool-versions: {name} must have exactly one version"
        for name in ("nodejs", "pnpm")
        if len(tools.get(name, [])) != 1
    ]
    # packageManager may end with a hash: pnpm@1.2.3+sha512.abc
    manager = re.fullmatch(r"pnpm@([^+]+)(\+.*)?", package.get("packageManager", ""))
    if not manager:
        found.append("package.json: packageManager must be pnpm@<version>")
    elif not found and tools["pnpm"] != [manager[1]]:
        found.append(f"pnpm is {tools['pnpm'][0]} in .tool-versions but {manager[1]} in package.json")
    return found


def main():
    root = Path(__file__).resolve().parent.parent
    found = check(
        (root / ".tool-versions").read_text(encoding="utf-8"),
        json.loads((root / "package.json").read_text(encoding="utf-8")),
    )
    print("\n".join(found) or "Tool versions match")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main())
