#!/usr/bin/env python3
"""Reduce an event log to the rows that the analysis needs, without anything that tells when it was played.

Usage: reduce.py <event log> > <name>.log
Whose plays may be published is described in README.md.
"""

import json
import sys

# The lives and the spell cards are not used by the analysis, but by the tests and by people who check it.
KEEP = {"f", "gap", "rewind", "ecl", "main", "boss", "spell", "lives", "miss", "bomb", "credit", "credit_end", "end"}


def reduce(text):
    first, *lines = text.split("\n")
    magic, version, header = first.split("\t")
    header = json.loads(header) | {
        "run": "01941f29-7c00-7000-8000-000000000000",
        "started": "2027-01-01T12:00:00+09:00",
    }
    header.pop("previous", None)
    yield "\t".join([magic, version, json.dumps(header, separators=(",", ":"))])
    frame = None
    for line in lines[:-1]:  # What follows the last line feed is unfinished.
        kind = line.split("\t", 1)[0]
        if kind == "f":
            # The last frame tells how long the stage was.
            if frame and frame.split("\t")[2] != line.split("\t")[2]:
                yield frame
            frame = line
        elif kind in KEEP:
            if frame:
                yield frame
                frame = None
            yield line
    if frame:
        yield frame


if __name__ == "__main__":
    with open(sys.argv[1], encoding="utf-8", newline="") as f:
        sys.stdout.write("\n".join(reduce(f.read())) + "\n")
