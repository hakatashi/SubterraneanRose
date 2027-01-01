#!/usr/bin/env python3
"""Check that two records of the same play are equal.

Usage:
  compare.py A B            two runs of the same scenario
  compare.py --replay A B   a play (A) and the playback of its replay (B)
  compare.py --partial A B  a play (A) and the playback of a replay that was saved before its end (B)
  compare.py --killed A B   two runs that ended with a kill, so the last seconds may be missing

The files are event logs (packages/event-format), or the trace.log of the driver, which has the same format.
What cannot be equal is left out: IDs, dates, real time, and the number of drawn frames.
With --replay, menus and the way the run ended are left out too, and also the last frame, because the game
takes the end of the input for a bomb (docs/design.md, section 11). The PIV may differ by less than 1000,
which a replay cuts off at the start of a stage. If it does, the score may differ too, by less than 1 in 5000,
because it is computed from the PIV.
"""

import argparse
import json
import sys

NOT_REPRODUCIBLE = {"clock"}
NOT_IN_REPLAY = {"menu", "mode", "flags", "choice", "credit", "credit_end", "end", "tool"}
HEADER_NOT_REPRODUCIBLE = {"run", "previous", "started"}
HEADER_IN_REPLAY = {"game", "exe", "mod", "difficulty", "character", "shot", "power", "score_unit", "sample"}
# The playback ends with the clear. The play goes on for about 120 frames while the menu is open, or for about 260 until
# the ending.
MAX_REPLAY_TAIL = 300
SAMPLED = {
    "f",
    "sample",
    "boss_hp",
    "timer",
    "keys",
    "main",
}  # All that may be in that tail. A miss must never be ignored.
MAX_PARTIAL_TAIL = 720  # The recorder saves the replay every 600 frames, and its log may be a second behind.
MAX_LOST_TAIL = 120  # The recorder writes to the file about once a second.
LOADING_FRAMES = 30  # After these, the game sets the frame of the stage back to 1.
MAX_SHOWN = 10


def read(data):
    """Return the header and a list of ((stage, frame), row). Rows before the first frame have the position None."""
    lines = data.split(b"\0", 1)[0].split(b"\n")[:-1]
    first = lines[0].decode("utf-8").split("\t") if lines else []
    if len(first) < 3 or first[0] != "throse-log":
        raise ValueError("not an event log")
    rows, at = [], None
    for line in lines[1:]:
        row = line.decode("utf-8", "replace").split("\t")
        if row[0] == "f":
            try:
                at = (int(row[2]), int(row[3]))
                row = ["f"]
            except (IndexError, ValueError):
                pass  # Damaged. The row itself is compared.
        rows.append((at, row))
    return json.loads(first[2]), rows


def without_loading_keys(rows):
    """Leave out the keys of the frames before a stage starts again. While a stage is loaded, its first 30 frames use up
    the input after the end of the stage before, and a playback that loads longer than the play runs out of it."""
    kept, loading = [], False
    for at, row in reversed(rows):
        if row[0] == "rewind":
            loading = True
        elif at and at[1] > LOADING_FRAMES:
            loading = False
        elif loading and row[0] == "keys":
            continue
        kept.append((at, row))
    return kept[::-1]


def close_enough(a, b, sample):
    """Compare two rows of a play and its replay."""
    if a == b:
        return True
    if a[0] != "sample" or b[0] != "sample" or len(a) != len(b) or len(a) > len(sample) + 1:
        return False
    a, b = dict(zip(sample, a[1:])), dict(zip(sample, b[1:]))
    piv_a, piv_b, score_a, score_b = a.pop("piv", "-"), b.pop("piv", "-"), a.pop("score", "-"), b.pop("score", "-")
    if "-" in (piv_a, piv_b) or a != b or not 0 <= float(piv_a) - float(piv_b) < 1000:
        return False
    if score_a == score_b:
        return True
    return (
        piv_a != piv_b
        and "-" not in (score_a, score_b)
        and 0 <= float(score_a) - float(score_b) < float(score_a) / 5000
    )


def compare(a, b, mode="same"):
    """Return a list of differences. It is empty if the records are equal."""
    partial = mode == "partial"
    if partial:
        mode = "replay"
    (header_a, a), (header_b, b) = read(a), read(b)
    keys = header_a.keys() | header_b.keys()
    keys = keys & HEADER_IN_REPLAY if mode == "replay" else keys - HEADER_NOT_REPRODUCIBLE
    found = [
        f"header: {k}: {header_a.get(k)!r} / {header_b.get(k)!r}"
        for k in sorted(keys)
        if header_a.get(k) != header_b.get(k)
    ]
    skip = NOT_REPRODUCIBLE | (NOT_IN_REPLAY if mode == "replay" else set())

    left_out = []

    def select(rows):
        if mode == "replay":
            rows = without_loading_keys(rows)
        rows = [r for r in rows if r[1][0] not in skip]
        # A frame in which only skipped rows were written does not count.
        rows = [r for r, after in zip(rows, rows[1:] + [(None, ["f"])]) if r[1] != ["f"] or after[1] != ["f"]]
        if mode == "replay" and rows:
            end = len(rows)
            while end and rows[end - 1][0] == rows[-1][0]:
                end -= 1
            left_out.extend(rows[end:])
            rows = rows[:end]
        return rows

    a, b = select(a), select(b)
    if not a or not b:
        return found + [f"nothing to compare: {len(a)} / {len(b)} rows"]

    different = 0
    for (at_a, row_a), (at_b, row_b) in zip(a, b):
        equal = close_enough(row_a, row_b, header_a.get("sample", [])) if mode == "replay" else row_a == row_b
        if at_a != at_b or not equal:
            different += 1
            if different <= MAX_SHOWN:
                found.append(f"{at_a} {' '.join(row_a)} / {at_b} {' '.join(row_b)}")
        if at_a != at_b:
            found.append("the records are out of step from here")
            return found
    if different > MAX_SHOWN:
        found.append(f"{different} different rows in total")

    if len(a) != len(b):
        end_a, end_b = a[-1][0], b[-1][0]
        allowed = {"same": -1, "replay": MAX_REPLAY_TAIL, "killed": MAX_LOST_TAIL}[mode]
        if partial:
            allowed = MAX_PARTIAL_TAIL if len(a) > len(b) else -1
        if None in (end_a, end_b) or end_a[0] != end_b[0] or abs(end_a[1] - end_b[1]) > allowed:
            found.append(f"different ends: {len(a)} rows until {end_a} / {len(b)} rows until {end_b}")
        elif mode == "replay" and not partial:
            rest = max(a, b, key=len)[min(len(a), len(b)) :]
            found += [
                f"only in one record: {at} {' '.join(row)}"
                for at, row in rest
                if row[0] not in SAMPLED and (at, row) not in left_out
            ][:MAX_SHOWN]
    return found


def main():
    parser = argparse.ArgumentParser(description="Check that two records of the same play are equal.")
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--replay", action="store_const", const="replay", dest="mode")
    group.add_argument("--killed", action="store_const", const="killed", dest="mode")
    group.add_argument("--partial", action="store_const", const="partial", dest="mode")
    parser.add_argument("a")
    parser.add_argument("b")
    args = parser.parse_args()
    with open(args.a, "rb") as a, open(args.b, "rb") as b:
        found = compare(a.read(), b.read(), args.mode or "same")
    print("\n".join(found) or "equal")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main())
