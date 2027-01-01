"""Check that the section tables are consistent. Run by `pnpm --filter @subrose/sections test`."""

import json
import re
import unittest
from pathlib import Path

FOLDER = Path(__file__).resolve().parent
ID = re.compile(r"th\d+-(\d|ex)-((chapter|midboss|boss)-\d+(-[a-z]+(-[a-z])?)?|intro|clear)")
MARKS = {"script", "called", "section", "idle"}
# Everything allowed in the tables. Names used inside the game must not get in under a new key.
STRINGS = re.compile(
    rf"{ID.pattern}|th\d+|chapter|midboss|boss|intro|clear|[ENHLX]|\d-\d+|TH\d+_ST\d_[A-Z0-9_]+|[0-9a-f]{{8}}"
    "|split|merge|add|remove|adjust"
)


def strings(value):
    if isinstance(value, str):
        yield value
    elif isinstance(value, dict):
        for v in value.values():
            yield from strings(v)
    elif isinstance(value, list):
        for v in value:
            yield from strings(v)


class SectionsTest(unittest.TestCase):
    def tables(self):
        paths = sorted(FOLDER.glob("th*.json"))
        self.assertTrue(paths)
        for path in paths:
            with self.subTest(path.name):
                yield json.loads(path.read_text(encoding="utf-8"))

    def test_only_known_strings(self):
        for table in self.tables():
            self.assertEqual([s for s in strings(table) if not STRINGS.fullmatch(s)], [])

    def test_sections(self):
        for table in self.tables():
            sections = [s for stage in table["stages"] for s in stage["sections"]]
            ids = [s["id"] for s in sections]
            self.assertEqual(len(ids), len(set(ids)))
            for s in sections:
                self.assertRegex(s["id"], f"^({ID.pattern})$")
                self.assertTrue(s["id"].startswith(table["game"] + "-"))
                self.assertIn(f"-{s['kind']}", s["id"])
                self.assertEqual("character" in s, "shot" in s)
                self.assertEqual("character" in s, re.search(r"-[a-z]+-[a-z]$", s["id"]) is not None, s["id"])
            for key in ("thprac", "spells"):
                values = [v for s in sections if key in s for v in (s[key].values() if key == "spells" else [s[key]])]
                self.assertEqual(len(values), len(set(values)), key)

    def test_names(self):
        # scripts/check_messages.py compares the languages with each other.
        names = json.loads((FOLDER / "locales/ja.json").read_text(encoding="utf-8"))
        used = set()
        for table in self.tables():
            for s in (s for stage in table["stages"] for s in stage["sections"]):
                # One name, or one for each difficulty
                keys = {s["id"]} if s["id"] in names else {f"{s['id']}.{d}" for d in s.get("spells", ["?"])}
                self.assertEqual(keys - set(names), set(), "no name")
                used |= keys
        self.assertEqual(set(names) - used, set(), "not in the tables")

    def test_positions(self):
        for table in self.tables():
            for stage in table["stages"]:
                ids = {s["id"] for s in stage["sections"]}
                fights = {s["id"] for s in stage["sections"] if s["kind"] in ("midboss", "boss")}
                chapters = [s for s in stage["sections"] if s["kind"] == "chapter"]
                self.assertEqual(len(chapters), len(stage["chapterMarks"]) + 1)
                self.assertEqual(stage["chapterMarks"], sorted(set(stage["chapterMarks"])))
                used = {r["section"] for f in stage["files"] for r in f["regions"] if "section" in r}
                self.assertEqual(used, fights)
                self.assertLessEqual(used, ids)
                scripts = []
                for f in stage["files"]:
                    starts = [r["at"] for r in f["regions"]]
                    self.assertEqual(starts, sorted(set(starts)))
                    self.assertLess(starts[-1], f["size"])
                    for r, end in zip(f["regions"], starts[1:] + [f["size"]]):
                        self.assertLessEqual(len(r), 2)
                        self.assertLessEqual(set(r) - {"at"}, MARKS)
                        if "script" in r:
                            scripts.append((f, r["at"], end))
                    called = {r["at"] for r in f["regions"] if "called" in r}
                    self.assertEqual({target for _, target in f["calls"]}, called)
                self.assertEqual(len(scripts), 1)
                f, begin, end = scripts[0]
                for at in stage["chapterMarks"] + [at for at, _ in f["calls"]]:
                    self.assertTrue(begin <= at < end)

    def test_life_pieces(self):
        for table in self.tables():
            # Of the attacks that depend on the difficulty or the shot type, a run only has one.
            counts = []
            for stage in table["stages"]:
                order = [s["id"] for s in stage["sections"]]
                kinds = {s["id"]: s["kind"] for s in stage["sections"]}
                pieces = stage["lifePieces"]
                ids = [p["section"] for p in pieces]
                self.assertEqual(ids, [i for i in order if i in ids])
                self.assertEqual(len(ids), len(set(ids)))
                counts.append(len({re.sub(r"(-(reimu|marisa))?-[a-z]+$", "", i) for i in ids}))
                self.assertLessEqual(sum("appears" in p or "missesFrom" in p for p in pieces), 1)
                for p in pieces:
                    if "missesFrom" in p:
                        file, at = p["missesFrom"]
                        self.assertIn({"at": at, "section": p["section"]}, stage["files"][file]["regions"])
                    self.assertLessEqual(
                        set(p), {"section", "since", "early", "lostAfterTimeout", "appears", "missesFrom"}
                    )
                    self.assertEqual(kinds[p["section"]] == "chapter", "appears" in p)
                    if "since" in p:
                        self.assertIn(kinds[p["since"]], ("intro", "midboss"))
                    if "appears" in p:
                        regions = [f["regions"] for f in stage["files"] if any("script" in r for r in f["regions"])]
                        before = [r for r in regions[0] if r["at"] <= p["appears"]]
                        self.assertTrue({"script", "called"} & set(before[-1]))
            # Design document, appendix A.2.
            if table["game"] == "th11":
                self.assertEqual(counts, [7, 7, 8, 9, 10, 9, 20])

    def test_history(self):
        for table in self.tables():
            history = table["history"]
            self.assertEqual([h["version"] for h in history], list(range(1, table["version"] + 1)))
            now = {s["id"] for stage in table["stages"] for s in stage["sections"]}
            retired, added = set(), set()
            for change in (c for h in history for c in h["changes"]):
                old, new = set(change["from"]), set(change["to"])
                if change["type"] == "adjust":
                    self.assertEqual(old, new)
                    continue
                self.assertFalse(new & (retired | added | old), "an ID must not be used again")
                retired |= old
                added |= new
            self.assertFalse(now & retired)
            self.assertLessEqual(added - retired, now)


if __name__ == "__main__":
    unittest.main()
