"""Tests that do not need the game. Run by CI."""

import tempfile
import threading
import unittest
from pathlib import Path
from unittest import mock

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

    def test_replay_must_reach_the_end(self):
        rest = ["f 900 1 900", "lives 1", "f 901 1 901", "lives 0"]
        self.assertTrue(compare(log(*PLAY, *rest), log(*PLAY, kind="replay"), "replay"))

    def test_replay_may_lack_only_samples_at_the_end(self):
        play = [*PLAY[:5], "f 30 1 20", "sample 5 5049660", "f 40 1 30", "sample 5 5049660", "f 41 1 31", "x 1"]
        self.assertEqual(compare(log(*play), log(*play[:7], kind="replay"), "replay"), [])
        play[5:5] = ["f 29 1 19", "lives 1"]
        self.assertTrue(compare(log(*play), log(*play[:7], kind="replay"), "replay"))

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

    def test_every_scenario_has_runs(self):
        self.assertEqual(run.SCENARIOS.keys(), run.RUNS.keys())
        for name, sessions in run.SCENARIOS.items():
            self.assertEqual(len(sessions), len(run.RUNS[name]))

    def test_nothing_ran(self):
        with tempfile.TemporaryDirectory() as folder:
            self.assertIn("the loader did not run", run.check(Path(folder), "start close", "", []))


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

        with tempfile.TemporaryDirectory() as folder, mock.patch.object(run, "play", play):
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
