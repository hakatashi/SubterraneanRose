#!/usr/bin/env python3
"""Check that commits contain nothing that must not be published.

Usage:
  check_public.py [<git rev-list arguments>...]   defaults to HEAD (the whole history)
  check_public.py --pre-push                      for the hook; reads the pushed refs from stdin

This looks at the history, not the working tree, because a file deleted in a later commit is
published too. The list of forbidden words cannot be published itself, so it is read from the
environment variable PRIVATE_PATTERNS (its content) or git config subrose.privatePatterns (a path).
A missing list is an error. Matched text is never printed, so that it does not end up in CI logs.
"""

import os
import re
import subprocess
import sys

MAX_BYTES = 2 * 1024 * 1024
GAME_EXT = {".dat", ".ecl", ".anm", ".std", ".msg", ".sht", ".bgm", ".exe", ".dll"}
GAME_MAGIC = {b"SCPT": "ECL", b"THA1": "game archive", b"MZ": "Windows executable"}
PUBLIC_RULES = [
    (
        "private IP address",
        re.compile(
            r"(?<![\d.])(?:10(?:\.\d{1,3}){3}|172\.(?:1[6-9]|2\d|3[01])(?:\.\d{1,3}){2}|192\.168(?:\.\d{1,3}){2})(?![\d.])"
        ),
    ),
    (
        "path in a user folder",
        re.compile(r"/home/(?!runner\b)[a-z][\w-]*/|[A-Z]:\\+Users\\+(?!runneradmin\b)\w+", re.IGNORECASE),
    ),
]
ZERO = re.compile(r"^0+$")


def git(*args, data=None):
    return subprocess.run(["git", *args], input=data, stdout=subprocess.PIPE, check=True).stdout


def parse_patterns(text):
    rules = []
    for line in text.splitlines():
        if not line.strip() or line.startswith("#"):
            continue
        name, sep, pattern = line.partition("\t")
        if not sep or not pattern:
            raise SystemExit("Malformed line in the list of forbidden words")
        rules.append((name, re.compile(pattern, re.IGNORECASE)))
    if not rules:
        raise SystemExit("The list of forbidden words is empty")
    return rules


def load_patterns():
    text = os.environ.get("PRIVATE_PATTERNS")
    if not text:
        found = subprocess.run(
            ["git", "config", "--type=path", "subrose.privatePatterns"], check=False, stdout=subprocess.PIPE, text=True
        )
        if found.returncode:
            raise SystemExit("No list of forbidden words. Run scripts/setup-hooks.sh")
        with open(found.stdout.strip(), encoding="utf-8") as f:
            text = f.read()
    return parse_patterns(text)


def scan_text(where, text, rules):
    return [
        f"{where}:{n}: {name}" for n, line in enumerate(text.splitlines(), 1) for name, rx in rules if rx.search(line)
    ]


def scan_file(path, data, rules):
    found = scan_text(f"{path} (file name)", path, rules)
    if os.path.splitext(path)[1].lower() in GAME_EXT:
        found.append(f"{path}: extension of game data or an executable")
    found += [f"{path}: content of type {kind}" for magic, kind in GAME_MAGIC.items() if data.startswith(magic)]
    if len(data) > MAX_BYTES:
        found.append(f"{path}: too large ({len(data)} bytes)")
    return found + scan_text(path, data.decode("utf-8", "replace"), rules)


def scan_commits(revs, rules):
    found = []
    for commit in git("rev-list", *revs).decode().split():
        found += scan_text(
            f"message of commit {commit[:10]}",
            git("log", "-1", "--format=%B", commit).decode("utf-8", "replace"),
            rules,
        )
    objects = [
        line.partition(" ")
        for line in git("-c", "core.quotePath=false", "rev-list", "--objects", *revs)
        .decode("utf-8", "replace")
        .splitlines()
    ]
    named = [(sha, path) for sha, _, path in objects if path]
    kinds = (
        git("cat-file", "--batch-check=%(objecttype)", data="".join(f"{s}\n" for s, _ in named).encode())
        .decode()
        .split()
    )
    for (sha, path), kind in zip(named, kinds):
        if kind == "blob":
            found += scan_file(path, git("cat-file", "blob", sha), rules)
    return found


def gitleaks(revs):
    # gitleaks parses the output of git log. Colors (color.ui=always) make it see no commits and succeed.
    opts = " ".join(["--no-color", *revs])
    return (
        subprocess.run(["gitleaks", "git", "--no-banner", "--redact", "--log-opts", opts], check=False).returncode == 0
    )


def push_revs(lines):
    """Return the range of commits that a push would newly publish, or [] if it only deletes refs."""
    new = [f[1] for f in (line.split() for line in lines) if len(f) == 4 and not ZERO.match(f[1])]
    return new + ["--not", "--remotes"] if new else []


def main(args):
    revs = push_revs(sys.stdin) if args == ["--pre-push"] else (args or ["HEAD"])
    if not revs:
        return 0
    found = scan_commits(revs, PUBLIC_RULES + load_patterns())
    for f in found:
        print(f, file=sys.stderr)
    clean = gitleaks(revs)
    if found or not clean:
        print("Found something that must not be published. Remove it from the commit history", file=sys.stderr)
        return 1
    print("Found nothing that must not be published")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
