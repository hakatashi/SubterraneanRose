#!/usr/bin/env python3
"""Check that the messages of all languages have the same keys and the same variables.

Every folder named "locales" must have one flat JSON file per language.
"""

import json
import re
import subprocess
import sys
from pathlib import Path

LOCALES = ("ja", "en", "zh-Hans")
# {{name}} and {{name, format}} for i18next, %{name} for rust-i18n
VARIABLE = re.compile(r"\{\{\s*(\w+)\s*(?:,[^}]*)?\}\}|%\{(\w+)\}")


def check(name, tables):
    """tables: locale -> {key: text}, or None if the file does not exist"""
    found = [f"{name}: {loc}.json not found" for loc in LOCALES if tables.get(loc) is None]
    tables = {loc: t for loc, t in tables.items() if t is not None}
    for key in sorted(set().union(*tables.values())):
        texts = {loc: t.get(key) for loc, t in tables.items()}
        bad = [loc for loc, text in texts.items() if not isinstance(text, str) or not text.strip()]
        if bad:
            found.append(f"{name}: {key}: missing or empty in {', '.join(bad)}")
        elif len({frozenset(VARIABLE.findall(text)) for text in texts.values()}) > 1:
            found.append(f"{name}: {key}: variables differ between languages")
    return found


def main():
    root = Path(
        subprocess.run(
            ["git", "rev-parse", "--show-toplevel"], stdout=subprocess.PIPE, text=True, check=True
        ).stdout.strip()
    )
    files = subprocess.run(
        ["git", "ls-files", "-co", "--exclude-standard", "-z", "*.json"],
        cwd=root,
        stdout=subprocess.PIPE,
        text=True,
        check=True,
    ).stdout
    folders = sorted({(root / f).parent for f in files.split("\0") if f and Path(f).parent.name == "locales"})
    if not folders:
        print("No messages found", file=sys.stderr)
        return 1
    found = []
    for folder in folders:
        paths = {loc: folder / f"{loc}.json" for loc in LOCALES}
        found += check(
            str(folder.relative_to(root)),
            {loc: json.loads(p.read_text(encoding="utf-8")) if p.exists() else None for loc, p in paths.items()},
        )
    print("\n".join(found) or f"No problems found in {len(folders)} message folders")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main())
