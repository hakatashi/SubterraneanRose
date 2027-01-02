"""Tests that do not need the game. Run by CI."""

import struct
import tempfile
import threading
import unittest
from pathlib import Path
from unittest import mock

import rpy
import run
from compare import compare

SAMPLES = Path(__file__).resolve().parents[2] / "packages/event-format/samples"
HEADER = 'throse-log\t1\t{"run":"%s","kind":"%s","game":"th11","sample":["score","piv"]}\n'


def log(*rows, run_id="a", kind="full"):
    return (HEADER % (run_id, kind) + "".join(r.replace(" ", "\t") + "\n" for r in rows)).encode()


GOOD, CRASH = "exit 0x0\n", "exit 0xc0000005\n"
FINISHED = (SAMPLES / "continue-in-place.log").read_bytes()  # Ends with an "end" row.
RUN = run.describe(FINISHED)[0]
UNFINISHED = (SAMPLES / "crashed.log").read_bytes().replace(b"\nbomb\t", b"\nother\t")  # No step uses a bomb.
PLAY = ["f 10 1 1", "lives 2", "sample 0 5049660", "f 19 1 10", "sample 5 5049660", "f 25 1 16", "bomb power=20>0"]


class CompareTest(unittest.TestCase):
    def test_samples_are_equal_to_themselves(self):
        paths = [p for p in SAMPLES.glob("*.log") if p.name not in ("bad-header.log", "not-a-log.log")]
        self.assertTrue(paths)
        for path in paths:
            with self.subTest(path.name):
                self.assertEqual(compare(path.read_bytes(), path.read_bytes()), [])

    def test_ids_time_and_drawn_frames_are_ignored(self):
        other = [
            "f 510 1 1",
            "lives 2",
            "sample 0 5049660",
            "f 515 1 6",
            "clock 1000",
            "f 519 1 10",
            "sample 5 5049660",
            "f 525 1 16",
            "bomb power=20>0",
        ]
        self.assertEqual(compare(log(*PLAY), log(*other, run_id="b")), [])

    def test_differences(self):
        for i, row in ((1, "lives 1"), (3, "f 19 1 11"), (4, "sample 6 5049660"), (0, "f 10 2 1")):
            with self.subTest(row):
                self.assertTrue(compare(log(*PLAY), log(*PLAY[:i], row, *PLAY[i + 1 :])))

    def test_missing_rows(self):
        self.assertTrue(compare(log(*PLAY), log(*PLAY[:1], *PLAY[2:])))
        self.assertTrue(compare(log(*PLAY), log(*PLAY[:5])))
        self.assertTrue(compare(log(), log()))

    def test_killed(self):
        self.assertEqual(compare(log(*PLAY), log(*PLAY[:5]), "killed"), [])
        self.assertTrue(compare(log(*PLAY, "f 900 1 900", "lives 1"), log(*PLAY), "killed"))

    def test_replay(self):
        replay = [r.replace("5049660", "5049000") for r in PLAY[:5]] + ["f 25 1 16", "bomb power=0>0"]
        self.assertEqual(compare(log(*PLAY, "end gameover"), log(*replay, kind="replay"), "replay"), [])
        self.assertTrue(compare(log(*PLAY), log(*replay)))
        self.assertTrue(compare(log(*PLAY), log(*[r.replace("5049660", "5040000") for r in PLAY]), "replay"))

    def test_score_of_a_replay_depends_on_the_piv(self):
        def one(score, piv):
            return log("f 10 1 1", "lives 2", f"sample {score} {piv}", "f 19 1 10", "lives 2", "f 20 1 11")

        play = one(4710160, 6160300)
        self.assertEqual(compare(play, one(4709849, 6159520), "replay"), [])
        for score, piv in ((4709849, 6160300), (4709000, 6159520), (4710161, 6159520)):
            with self.subTest(score=score, piv=piv):
                self.assertTrue(compare(play, one(score, piv), "replay"))

    def test_keys_while_a_stage_is_loaded(self):
        def one(before, after):
            return log(
                "f 1 4 1",
                "keys 1",
                *before,
                "f 31 4 1",
                "rewind 30",
                *after,
                "f 60 4 30",
                "lives 1",
                "f 61 4 31",
                "x 1",
            )

        play, released = one([], []), ["f 20 4 20", "keys 0"]
        self.assertEqual(compare(play, one(released, []), "replay"), [])
        self.assertTrue(compare(play, one([], ["f 50 4 20", "keys 0"]), "replay"))
        self.assertTrue(compare(play, one(["f 20 4 20", "lives 2"], []), "replay"))
        self.assertTrue(compare(play, one(released, [])))

    def test_replay_must_reach_the_end(self):
        rest = ["f 900 1 900", "lives 1", "f 901 1 901", "lives 0"]
        self.assertTrue(compare(log(*PLAY, *rest), log(*PLAY, kind="replay"), "replay"))

    def test_partial_replay_is_a_part_of_the_play(self):
        rest = ["f 700 1 690", "lives 1", "f 701 1 691", "lives 0"]
        replay = log(*PLAY, kind="replay")
        self.assertEqual(compare(log(*PLAY, *rest), replay, "partial"), [])
        self.assertTrue(compare(log(*PLAY, "f 900 1 900", "lives 1", "f 901 1 901", "lives 0"), replay, "partial"))
        self.assertTrue(compare(log(*PLAY), log(*PLAY, *rest, kind="replay"), "partial"))

    def test_replay_may_lack_only_samples_at_the_end(self):
        play = [*PLAY[:5], "f 30 1 20", "sample 5 5049660", "f 40 1 30", "sample 5 5049660", "f 41 1 31", "x 1"]
        self.assertEqual(compare(log(*play), log(*play[:7], kind="replay"), "replay"), [])
        play[5:5] = ["f 29 1 19", "lives 1"]
        self.assertTrue(compare(log(*play), log(*play[:6], "x 1", kind="replay"), "replay"))

    def test_last_frame_of_a_replay(self):
        start = [*PLAY[:5], "f 30 1 20", "sample 5 5049660", "f 31 1 21"]
        play = log(*start, "msg 0", "f 40 1 30", "sample 5 5049660", "f 41 1 31", "x 1")
        self.assertEqual(compare(play, log(*start, "msg 0", kind="replay"), "replay"), [])
        self.assertTrue(compare(play, log(*start, "x 0", kind="replay"), "replay"))

    def test_not_a_log(self):
        with self.assertRaises(ValueError):
            compare(b"", log(*PLAY))


class CheckTest(unittest.TestCase):
    def check(self, steps, done, printed, starts=(), recorder="loaded", logs=(FINISHED,), runs=(RUN,), sender=False):
        with tempfile.TemporaryDirectory() as folder:
            out = Path(folder)
            (out / "driver.log").write_text("".join(f"1\tdone\t{s}\n" for s in done) + f"1\trecorder\t{recorder}\n")
            (out / "throse/starts").mkdir(parents=True)
            for name in starts:
                (out / "throse/starts" / name).write_text("x")
            (out / "throse/runs").mkdir()
            for i, data in enumerate(logs):
                (out / f"throse/runs/{i}.log").write_bytes(data)
            return run.check(out, steps, printed, list(runs), sender)

    def test_good(self):
        self.assertEqual(self.check("start close", ["start", "close"], "exit 0x0\n"), [])
        self.assertEqual(
            self.check("start kill", ["start", "kill"], "exit 0x9\n", logs=[UNFINISHED], runs=["full - -"]), []
        )

    def test_bad(self):
        self.assertTrue(self.check("start close", ["start"], "exit 0x0\n"))
        self.assertTrue(self.check("start close", ["start", "close"], "exit 0xc0000005\n"))
        self.assertTrue(self.check("start close", ["start", "close"], "timeout\n"))
        self.assertTrue(self.check("start close", ["start", "close"], "exit 0x0\n", ["bundled_1"]))
        self.assertTrue(self.check("start close", ["start", "close"], "exit 0x0\n", recorder="missing"))
        self.assertTrue(self.check("start close", ["start", "close"], "exit 0x0\n", sender=True))

    def test_bad_logs(self):
        for logs in ((), (UNFINISHED,), (FINISHED, b""), (FINISHED + b"f 1\n",)):
            with self.subTest(logs):
                self.assertTrue(self.check("start close", ["start", "close"], "exit 0x0\n", logs=logs))
        self.assertTrue(self.check("start kill", ["start", "kill"], "exit 0x9\n", runs=["full - -"]))

    def test_runs(self):
        def check(steps, runs, *logs):
            return self.check(steps, steps.split(), "exit 0x0\n", logs=logs, runs=runs)

        over = log("credit_end 1 gameover", "choice continue", "end gameover")
        header = (HEADER % ("b", "continued")).replace('"game"', '"previous":"a","game"')
        after = header.encode() + b"credit_end\t1\ttitle\nchoice\ttitle\nend\ttitle\n"
        runs = ["full gameover continue", "continued title title"]
        with mock.patch.object(run, "read_log", lambda _: {"status": "ok", "skipped": 0}):
            self.assertEqual(check("start close", runs, over, after), [])
            self.assertTrue(check("start close", runs, over))
            self.assertTrue(check("start close", runs, over, after.replace(b'"a"', b'"c"')))
            self.assertTrue(check("start close", runs[1:], after))
            self.assertTrue(check("start bomb:2 close", runs, over, after + b"bomb\ta=1\n"))
            self.assertEqual(check("start bomb:1 close", runs, over, after + b"bomb\ta=1\n"), [])

    def test_cheats(self):
        def check(steps, *rows):
            data = log(*rows, "end title")
            with mock.patch.object(run, "read_log", lambda _: {"status": "ok", "skipped": 0}):
                return self.check(steps, steps.split(), "exit 0x0\n", logs=[data], runs=["full title -"])

        off, on = "tool thprac version=- invincible=0 lives=0", "tool thprac version=- invincible=1 lives=0"
        self.assertEqual(check("start close", off), [])
        self.assertEqual(check("god start mortal close", on, off), [])
        self.assertEqual(check("start cheat:invincible close", on), [])
        for steps, rows in (("start close", [on]), ("god start close", [off]), ("start cheat:lives close", [on])):
            self.assertTrue(check(steps, *rows))
        self.assertTrue(check("start close", "tool thprac version=- lives=-"))

    def test_every_scenario_has_runs(self):
        self.assertEqual(run.SCENARIOS.keys(), run.RUNS.keys())
        for name, sessions in run.SCENARIOS.items():
            self.assertEqual(len(sessions), len(run.RUNS[name]))
        for name, playbacks in run.PLAYBACKS.items():
            for number, *_ in playbacks:
                self.assertLess(number, len(run.RUNS[name][0]))

    def test_nothing_ran(self):
        with tempfile.TemporaryDirectory() as folder:
            self.assertIn("the loader did not run", run.check(Path(folder), "start close", "", []))


def replay_file(inputs=b"\1\0\0\0\0\0" * 50, name=b"AUTO    ", score=5, stage=1, spell_time=0):
    """Make a replay with one stage. The compression of the recorder is tested in rows_test.cpp."""
    head = bytearray(rpy.BODY_HEADER)
    head[:8] = name
    struct.pack_into("<i", head, 0x14, score)
    struct.pack_into("<i", head, 0x58, 1)
    rates = b"\x3c" * 2
    stage_head = struct.pack("<H2xii", stage, len(inputs) // rpy.INPUT, len(inputs) + len(rates))
    stage_head = (stage_head.ljust(0x3C, b"\0") + struct.pack("<i", spell_time)).ljust(rpy.STAGE_HEADER, b"\0")
    body = bytes(head) + stage_head + inputs + rates
    bits = "".join(f"1{byte:08b}" for byte in body) + "0" * 14
    bits = bits.ljust((len(bits) + 7) // 8 * 8, "0")
    packed = int(bits, 2).to_bytes(len(bits) // 8, "big")
    for key, step, block in ((0x3D, 0x7A, 0x40), (0xAA, 0xE1, 0x800)):
        # Decrypting tells where every byte goes and with what it is combined.
        zero = rpy.decrypt(bytes(len(packed)), key, step, block)
        places = [0] * len(packed)
        for shift in (0, 8, 16):
            moved = rpy.decrypt(bytes(i >> shift & 0xFF for i in range(len(packed))), key, step, block)
            places = [p | (m ^ z) << shift for p, m, z in zip(places, moved, zero)]
        secret = bytearray(len(packed))
        for to, place in enumerate(places):
            secret[place] = packed[to] ^ zero[to]
        packed = bytes(secret)
    text = b"title\r\nScore %d\r\n" % score
    user = b"USER" + struct.pack("<II", 12 + len(text), 0) + text
    size = rpy.HEADER + len(packed)
    return b"t11r" + struct.pack("<8xI12xII", size, len(packed), len(body)) + packed + user


class ReplayTest(unittest.TestCase):
    def test_read(self):
        file = replay_file()
        self.assertEqual(rpy.name(file), "AUTO")
        self.assertEqual(list(rpy.read(file)[1]), [1])
        for bad in (b"", file[:200], file[:0x1C] + b"\1" + file[0x1D:], file[:60] + b"\xff\xff" + file[62:]):
            with self.assertRaises((ValueError, struct.error)):
                rpy.read(bad)

    def test_differences(self):
        ours = replay_file()
        frame = b"\1\0\0\0\0\0"
        self.assertEqual(rpy.differences(ours, replay_file(name=b"KOYI    ")), [])
        self.assertEqual(rpy.differences(ours, replay_file(frame * 170)), [])
        for other in ({"score": 6}, {"stage": 2}, {"inputs": frame * 49}, {"inputs": frame * 300}):
            with self.subTest(other):
                self.assertTrue(rpy.differences(ours, replay_file(**other)))

    def test_same_play(self):
        # The clock gives other times of the spells each time, but both files of one play have the same.
        one, other = replay_file(spell_time=1), replay_file(spell_time=2)
        self.assertTrue(rpy.same_play(one, other))
        self.assertTrue(rpy.differences(one, other))
        frame = b"\1\0\0\0\0\0"
        self.assertTrue(rpy.same_play(replay_file(frame * 53), one))
        changed = frame * 49 + b"\2\0\0\0\0\0"
        for other in ({"stage": 2}, {"inputs": changed}, {"inputs": frame * 300}):
            with self.subTest(other):
                self.assertFalse(rpy.same_play(one, replay_file(**other)))

    def test_every_run_has_one_replay(self):
        def check(files, game=None):
            with tempfile.TemporaryDirectory() as folder:
                out = Path(folder)
                for path in ("throse/runs", "replay"):
                    (out / path).mkdir(parents=True)
                for name, data in files.items():
                    (out / "throse/runs" / name).write_bytes(data)
                if game:
                    (out / "replay/th11_01.rpy").write_bytes(game)
                return run.check_replays(out)

        good, title, closed = replay_file(), log("end title"), log("end exit")
        self.assertEqual(check({"1.log": title, "1.rpy": good}), [])
        self.assertEqual(check({"1.log": title, "1.rpy": good}, good), [])
        self.assertEqual(check({"1.log": closed, "1.partial.rpy": good}), [])
        self.assertEqual(check({"1.log": log("lives 1"), "1.partial.rpy": good}), [])
        self.assertEqual(check({"1.log": log("end unknown", kind="replay")}), [])
        self.assertTrue(check({"1.log": title}))
        self.assertTrue(check({"1.log": title, "1.rpy": good[:200]}))
        self.assertTrue(check({"1.log": title, "1.rpy": good}, replay_file(score=6)))
        self.assertTrue(check({"1.log": title, "1.rpy": good, "1.partial.rpy": good}))
        self.assertTrue(check({"1.log": title, "1.rpy": good, "1.partial.rpy.tmp": good}))
        self.assertTrue(check({"1.log": log("end unknown", kind="replay"), "1.rpy": good}))


class CrashTest(unittest.TestCase):
    """What happens when the game crashes. Each result is (rows of trace.log, what the launcher printed)."""

    def turn(self, *results):
        results = iter(results)

        def play(config, build, steps, out, replay, options):
            rows, printed = next(results)
            (out / "throse/starts").mkdir(parents=True)
            (out / "trace.log").write_bytes(log(*rows))
            if printed == GOOD:
                (out / "throse/runs").mkdir()
                (out / "throse/runs/1.log").write_bytes(FINISHED)
            done = steps.split() if printed == GOOD else []
            (out / "driver.log").write_text("".join(f"1\tdone\t{s}\n" for s in done) + "1\trecorder\tloaded\n")
            return printed

        patches = mock.patch.multiple(run, play=play, check_replays=lambda out: [])
        with tempfile.TemporaryDirectory() as folder, patches:
            return run.run_turn({}, Path(folder), Path(folder), [("start close", [RUN])], None, threading.Semaphore(1))

    def test_a_crash_while_loading_is_tried_again_and_shown(self):
        problems, notes = self.turn(([], CRASH), ([], CRASH), (PLAY, GOOD))
        self.assertEqual((problems, len(notes)), ([], 2))

    def test_a_crash_while_playing_is_a_failure(self):
        problems, notes = self.turn((PLAY, CRASH), (PLAY, GOOD))
        self.assertTrue(problems)
        self.assertEqual(notes, [])

    def test_the_tries_are_limited(self):
        self.assertTrue(self.turn(*[([], CRASH)] * run.MAX_STARTS)[0])


if __name__ == "__main__":
    unittest.main()
