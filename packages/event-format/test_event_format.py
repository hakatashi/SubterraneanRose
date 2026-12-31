"""Read the samples of the event log. Run by `pnpm --filter @subrose/event-format test`.

read_log() follows README.md as directly as possible. It is not used by the product.
"""

import json
import unittest
from pathlib import Path

SAMPLES = Path(__file__).resolve().parent / "samples"
REQUIRED = {
    "run",
    "kind",
    "game",
    "exe",
    "mod",
    "loader",
    "tools",
    "started",
    "difficulty",
    "character",
    "shot",
    "initial",
    "score_unit",
    "sample",
}
REASONS = {"clear", "gameover", "retry", "title", "exit", "unknown"}


def integer(text):
    int(text)


def number(text):
    if text != "-":
        float(text)


def pair(text):
    if "=" not in text:
        raise ValueError(text)


def reason(text):
    if text not in REASONS:
        raise ValueError(text)


# kind -> (columns that must exist, check of the optional rest or None to ignore it)
ROWS = {
    "f": ([integer] * 3, None),
    "clock": ([number], None),
    "gap": ([integer], None),
    "rewind": ([integer], None),
    "ecl": ([integer, str], None),
    "main": ([number] * 3, None),
    "boss": ([integer] + [number] * 2, None),
    "spell": ([number] * 2, None),
    "player": ([number], None),
    "bombing": ([number], None),
    "lives": ([number], None),
    "life_pieces": ([number], None),
    "bombs": ([number], None),
    "bomb_pieces": ([number], None),
    "continues": ([number], None),
    "keys": ([number], None),
    "msg": ([number], None),
    "flags": ([number], None),
    "mode": ([number], None),
    "menu": ([number] * 3, None),
    "tool": ([str], pair),
    "boss_hp": ([integer, number], None),
    "boss_timeout": ([integer, number], None),
    "timer": ([integer, number], None),
    "miss": ([], pair),
    "bomb": ([], pair),
    "credit": ([integer] * 2, None),
    "credit_end": ([integer, reason], None),
    "choice": ([str], None),
    "end": ([reason], None),
}
NO_BOSS = ([integer, str], None)  # "boss <slot> -"


def row_format(kind, values, header):
    if kind == "sample":
        return [number] * len(header["sample"]), None
    if kind == "boss" and values[1:2] == ["-"]:
        return NO_BOSS
    return ROWS.get(kind, ([], None))


def read_log(data):
    data = data.split(b"\0", 1)[0]
    lines = data.split(b"\n")[:-1]  # What follows the last line feed is unfinished.
    try:
        magic, version, header = lines[0].decode("utf-8").split("\t")[:3]
        if magic != "throse-log":
            return {"status": "invalid"}
        version = int(version)
        if version < 1:
            return {"status": "invalid"}
        if version > 1:
            return {"status": "unsupported_version"}
        header = json.loads(header)
    except (IndexError, ValueError):
        return {"status": "invalid"}
    if not isinstance(header, dict) or not REQUIRED <= header.keys() or not isinstance(header["sample"], list):
        return {"status": "invalid"}
    rows, skipped, end = [], 0, None
    for line in lines[1:]:
        if end:
            skipped += 1
            continue
        try:
            kind, *values = line.decode("utf-8").split("\t")
            columns, rest = row_format(kind, values, header)
            if len(values) < len(columns):
                raise ValueError(line)
            for check, value in zip(columns, values):
                check(value)
            for value in values[len(columns) :] if rest else []:
                rest(value)
        except ValueError:
            skipped += 1
            continue
        rows.append((kind, values))
        if kind == "end":
            end = values[0]
    ticks = [int(v[0]) for k, v in rows if k == "f"]
    count = [k for k, _ in rows].count
    return {
        "status": "ok",
        "skipped": skipped,
        "credits": count("credit"),
        "end": end,
        "misses": count("miss"),
        "bombs": count("bomb"),
        "frames": [ticks[0], ticks[-1]] if ticks else None,
        "previous": header.get("previous"),
    }


class EventFormatTest(unittest.TestCase):
    def test_samples(self):
        expected = json.loads((SAMPLES / "expected.json").read_text(encoding="utf-8"))
        self.assertEqual({p.name for p in SAMPLES.glob("*.log")}, set(expected))
        for name, want in expected.items():
            with self.subTest(name):
                self.assertEqual(read_log((SAMPLES / name).read_bytes()), want)

    def test_cut_anywhere(self):
        """A file that ends at any byte is still readable and never has unreadable rows."""
        data = (SAMPLES / "gameover-continue.log").read_bytes()
        for n in range(data.index(b"\n") + 1, len(data)):
            result = read_log(data[:n])
            self.assertEqual((result["status"], result["skipped"], result["end"]), ("ok", 0, None))


if __name__ == "__main__":
    unittest.main()
