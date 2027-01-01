#!/usr/bin/env python3
"""What the runner on the Windows PC may do on this machine. The only command of its SSH key (see README.md).

Usage: serve.py <folder>    the command of the runner comes in SSH_ORIGINAL_COMMAND

  next                    print the oldest request that has no results, or nothing
  artifact <job> <name>   print a file of a request
  result <job>            store the results of a request from stdin, once

This is installed as a copy of this one file, so it uses nothing else from the repository.
"""

import os
import re
import shutil
import sys
import tempfile
from pathlib import Path

ID = re.compile(r"[0-9a-z-]{1,40}", re.ASCII)
ARTIFACTS = ("mod", "scenario", "sender")
MAX_RESULT = 256 * 1024 * 1024


def waiting(root):
    """The requests without results, the oldest first, because their IDs begin with the time."""
    jobs = sorted(p for p in (root / "queue").glob("*") if ID.fullmatch(p.name) and (p / "job.json").is_file())
    return [p for p in jobs if not (root / "results" / f"{p.name}.zip").exists()]


def store(root, job, source):
    results = root / "results"
    results.mkdir(exist_ok=True)
    fd, name = tempfile.mkstemp(dir=results, suffix=".part")
    try:
        with os.fdopen(fd, "wb") as f:
            size = 0
            while block := source.read(1 << 20):
                size += len(block)
                if size > MAX_RESULT:
                    raise SystemExit("too large")
                f.write(block)
        if not size:
            raise SystemExit("no results")
        os.replace(name, results / f"{job}.zip")
    finally:
        Path(name).unlink(missing_ok=True)


def serve(root, command, source, out):
    match command.split(" "):
        case ["next"]:
            for job in waiting(root)[:1]:
                out.write((job / "job.json").read_bytes())
            return
        case ["artifact", job, name] if name in ARTIFACTS:
            for path in [p for p in waiting(root) if p.name == job]:
                with open(path / f"{name}.zip", "rb") as f:
                    shutil.copyfileobj(f, out)
                return
        case ["result", job]:
            if job in [p.name for p in waiting(root)]:
                store(root, job, source)
                return
    raise SystemExit("refused")


if __name__ == "__main__":
    serve(Path(sys.argv[1]), os.environ.get("SSH_ORIGINAL_COMMAND", ""), sys.stdin.buffer, sys.stdout.buffer)
