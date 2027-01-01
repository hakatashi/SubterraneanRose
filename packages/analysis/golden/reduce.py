#!/usr/bin/env python3
"""Reduce an event log to the rows that the analysis needs, without anything that tells when it was played.

Usage: reduce.py <event log> > <name>.log
Whose plays may be published is described in README.md.
"""

import json
import sys

KEEP = {
    "f",
    "gap",
    "rewind",
    "ecl",
    "main",
    "boss",
    "boss_timeout",
    "timer",
    "spell",
    "lives",
    "life_pieces",
    "player",
    "bombing",
    "sample",
    "miss",
    "bomb",
    "credit",
    "credit_end",
    "end",
}


def reduce(text):
    first, *lines = text.split("\n")
    magic, version, header = first.split("\t")
    header = json.loads(header) | {
        "run": "01941f29-7c00-7000-8000-000000000000",
        "started": "2027-01-01T12:00:00+09:00",
    }
    header.pop("previous", None)
    power = header["sample"].index("power") + 1
    header["sample"] = ["power"]
    yield "\t".join([magic, version, json.dumps(header, separators=(",", ":"))])
    frame = stage = sample = None
    for line in lines[:-1]:  # What follows the last line feed is unfinished.
        columns = line.split("\t")
        kind = columns[0]
        if kind == "f":
            # The last frame tells how long the stage was.
            if frame and frame.split("\t")[2] != columns[2]:
                yield frame
            if columns[2] != stage:
                stage, sample = columns[2], None
            frame = line
        elif kind in KEEP:
            if kind in ("rewind", "gap"):
                sample = None
            if kind == "sample":
                # Only the power, and only when it changed.
                line = f"sample\t{columns[power]}"
                if line == sample:
                    continue
                sample = line
            # Only the last moments of an attack tell whether its time ran out.
            if kind == "timer" and columns[2] != "-" and int(columns[2]) > 10:
                continue
            if frame:
                yield frame
                frame = None
            yield line
    if frame:
        yield frame


if __name__ == "__main__":
    with open(sys.argv[1], encoding="utf-8", newline="") as f:
        sys.stdout.write("\n".join(reduce(f.read())) + "\n")
