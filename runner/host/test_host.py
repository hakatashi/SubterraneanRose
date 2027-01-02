"""Tests that need neither the PC nor GitHub. Run by CI."""

import io
import json
import shutil
import tempfile
import unittest
import zipfile
from contextlib import redirect_stdout
from pathlib import Path
from unittest import mock

import request
import serve

TESTS = json.loads((Path(__file__).resolve().parents[1] / "tests.json").read_text(encoding="utf-8"))


class ServeTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        for job in ("2-b", "1-a"):
            path = self.root / "queue" / job
            path.mkdir(parents=True)
            (path / "job.json").write_text(job)
            (path / "mod.zip").write_bytes(b"mod of " + job.encode())
        (self.root / "secret.zip").write_text("secret")

    def serve(self, command, data=b""):
        out = io.BytesIO()
        serve.serve(self.root, command, io.BytesIO(data), out)
        return out.getvalue()

    def test_a_request_until_its_results(self):
        self.assertEqual(self.serve("next"), b"1-a")
        self.assertEqual(self.serve("next"), b"1-a")
        self.assertEqual(self.serve("artifact 1-a mod"), b"mod of 1-a")
        self.serve("result 1-a", b"results")
        self.assertEqual((self.root / "results/1-a.zip").read_bytes(), b"results")
        self.assertEqual(self.serve("next"), b"2-b")
        self.serve("result 2-b", b"results")
        self.assertEqual(self.serve("next"), b"")

    def test_everything_else_is_refused(self):
        self.serve("result 1-a", b"first")
        for command in (
            "",
            "sh",
            "next 1",
            "artifact 2-b ../../secret",
            "artifact ../.. secret",
            "artifact 2-b job.json",
            "artifact 1-a mod",
            "result 1-a",
            "result 3-c",
            "result ../x",
            "result 2-b; sh",
        ):
            with self.subTest(command), self.assertRaises(SystemExit):
                self.serve(command, b"second")
        self.assertEqual((self.root / "results/1-a.zip").read_bytes(), b"first")

    def test_bad_results_leave_nothing(self):
        with mock.patch.object(serve, "MAX_RESULT", 3):
            for data in (b"", b"1234"):
                with self.assertRaises(SystemExit):
                    self.serve("result 1-a", data)
        self.assertEqual(list((self.root / "results").iterdir()), [])

    def test_the_number_of_tests(self):
        many = {f"t{i}": {} for i in range(21)}
        self.assertEqual(request.choose(many, ["t1", "t0", "t1"]), ["t1", "t0"])
        self.assertEqual(len(request.choose(many, list(many)[:20])), 20)
        for names in ([], list(many), ["other"]):
            with self.subTest(names), self.assertRaises(SystemExit):
                request.choose(many, names)

    def test_a_request_is_not_seen_before_it_is_complete(self):
        def download(run, folder):
            self.assertEqual(self.serve("next"), b"1-a")
            self.assertNotIn(folder.name, [p.name for p in serve.waiting(self.root)])
            with zipfile.ZipFile(folder / "scenario.zip", "w") as archive:
                archive.writestr("tests.json", json.dumps({"new": {"default": True}, "other": {}}))

        with mock.patch.object(request, "download", download):
            with self.assertRaises(SystemExit):
                request.put(self.root, 5, ["proxy"])  # Not in that build.
            job, tests, names = request.put(self.root, 5, [])
        self.assertEqual((list(tests), names), (["new", "other"], ["new"]))
        self.assertEqual([p.name for p in serve.waiting(self.root)], ["1-a", "2-b", job])
        written = json.loads((self.root / "queue" / job / "job.json").read_text())
        self.assertEqual(written, {"id": job, "run": 5, "tests": ["new"]})

    def test_playbacks_are_prepared_before_the_request(self):
        def download(run, folder):
            with zipfile.ZipFile(folder / "scenario.zip", "w") as archive:
                archive.writestr("tests.json", json.dumps(TESTS))

        with (
            mock.patch.object(request, "download", download),
            mock.patch.object(request.scenarios, "load_config", side_effect=SystemExit("not found")),
        ):
            with self.assertRaises(SystemExit):
                request.put(self.root, 5, ["clear"])
            self.assertEqual([p.name for p in (self.root / "queue").iterdir() if p.name not in ("1-a", "2-b")], [])
            request.put(self.root, 5, ["proxy"])


class JudgeTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.known_files()

    def results(self, name, route="proxy", printed=None, picture=True, recorder=True, **tool):
        """Make the files of a good test, or of one with the given differences."""
        test, out = TESTS[name], self.root / name
        thprac, version = tool.get("thprac", test["thprac"]), tool.get("version", "2.3.1.1")
        shutil.rmtree(out, ignore_errors=True)
        for folder in ("throse/starts", "throse/runs", "snapshot"):
            (out / folder).mkdir(parents=True, exist_ok=True)
        rows = [("done", s) for s in test["steps"].split()]
        rows += [("recorder", "loaded" if recorder else "missing")]
        rows += [("thcrap", "loaded" if test["route"] == "thcrap" else "missing")]
        rows += [("thprac", "loaded" if test["thprac"] else "missing")]
        (out / "driver.log").write_text("".join(f"1\t{a}\t{b}\n" for a, b in rows))
        (out / "run.log").write_text(printed or request.scenarios.EXITS[test["steps"].split()[-1]] + "\n")
        if picture:
            (out / "snapshot" / ("th000.png" if test["route"] == "thcrap" else "th000.bmp")).write_bytes(b"x")
        if recorder:
            (out / "throse/sender.lock").touch()
            previous = None  # The run that was continued.
            for i, run in enumerate(test["runs"] or ["full gameover title"]):
                kind, end, choice = run.split()
                header = {"run": str(i), "kind": kind, "previous": previous, "loader": {"route": route}}
                header["tools"] = ["thprac"] if thprac else []
                previous = str(i) if choice == "continue" else None
                cheat = int("god" in test["steps"].split())
                row = f"tool\tthprac\tversion={version}\tinvincible={cheat}\n" if thprac or cheat else ""
                log = f"throse-log\t1\t{json.dumps(header)}\n{row}choice\t{choice}\nend\t{end}\n"
                (out / f"throse/runs/{i}.log").write_text(log)
                request.scenarios.auto_replay(out / f"throse/runs/{i}.log")[0].touch()
        return out

    def known_files(self):
        """The logs and the replays above are not complete enough to be read."""
        scenarios = mock.patch.multiple(
            request.scenarios, read_log=lambda _: {"status": "ok", "skipped": 0}, rpy=mock.DEFAULT
        )
        scenarios.start()
        self.addCleanup(scenarios.stop)

    def judge(self, name, outcome="ended", left=(), **differences):
        out = self.results(name, **differences)
        return request.judge(out, TESTS[name], outcome, list(left))

    def test_good(self):
        for name, test in TESTS.items():
            with self.subTest(name):
                self.assertEqual(self.judge(name, route=test["route"], recorder=not test.get("broken")), [])

    def test_bad(self):
        self.assertTrue(self.judge("proxy", route="thcrap"))
        self.assertTrue(self.judge("proxy", outcome="timeout"))
        self.assertTrue(self.judge("proxy", left=["throse-sender.exe"]))
        self.assertTrue(self.judge("proxy", printed="exit 0xc0000005\n"))
        self.assertTrue(self.judge("proxy", recorder=False))
        self.assertTrue(self.judge("proxy", thprac=True))
        self.assertTrue(self.judge("proxy-thprac", thprac=False))
        self.assertTrue(self.judge("proxy-thprac", version="-"))

    def test_a_missing_picture(self):
        self.assertEqual(self.judge("proxy", picture=False), ["the game saved no picture"])

    def test_a_missing_replay(self):
        for name, path in (("clear", "0.rpy"), ("crash", "0.partial.rpy")):
            out = self.results(name)
            self.assertEqual(request.judge(out, TESTS[name], "ended", []), [])
            (out / "throse/runs" / path).unlink()
            [problem] = request.judge(out, TESTS[name], "ended", [])
            self.assertIn(path, problem)

    def test_the_replays_are_played_back(self):
        out = self.results("clear")
        ran = {"name": "clear", "outcome": "ended", "left": []}
        result = {"commit": "c", "runner": "1", "tests": [ran]}
        for problems in ([], ["a difference"]):
            with (
                mock.patch.object(request.scenarios, "load_config", dict),
                mock.patch.object(request.scenarios, "play_back", return_value=(problems, ["a note"])) as play_back,
                redirect_stdout(io.StringIO()) as printed,
            ):
                good = request.report(self.root, result, TESTS, ["clear"], self.root / "build")
            self.assertEqual(good, not problems)
            self.assertIn("note: playing back: a note", printed.getvalue())
            [call] = play_back.call_args_list
            session = ("god replay replay-end close", ["replay unknown -"])
            self.assertEqual(call.args[1:6], (self.root / "build", out, out / "playback-0", 0, session))

    def test_a_failed_playback_does_not_hide_the_other_tests(self):
        for name in ("crash", "proxy"):
            self.results(name)
        tests = [{"name": n, "outcome": "ended", "left": []} for n in ("crash", "proxy")]
        result = {"commit": "c", "runner": "1", "tests": tests}
        with (
            mock.patch.object(request, "play_back", side_effect=[OSError("no docker"), ([], [])]),
            redirect_stdout(io.StringIO()) as printed,
        ):
            self.assertFalse(request.report(self.root, result, TESTS, ["crash", "proxy"], self.root / "build"))
        self.assertIn("no docker", printed.getvalue())
        self.assertIn("ok\tproxy", printed.getvalue())

    def test_missing_tools(self):
        out = self.results("proxy")
        out.rename(self.root / "thcrap-thprac")
        problems = request.judge(self.root / "thcrap-thprac", TESTS["thcrap-thprac"], "ended", [])
        self.assertEqual(len([p for p in problems if " was not there" in p]), 2)

    def test_a_damaged_recorder_must_be_noticed_and_harmless(self):
        self.assertTrue(self.judge("broken"))
        self.assertTrue(self.judge("broken", recorder=False, printed="exit 0xc0000005\n"))
        self.assertTrue(self.judge("broken", recorder=False, left=["throse-sender.exe"]))
        shutil.rmtree(self.root / "broken/throse")
        self.assertIn("the loader did not run", request.judge(self.root / "broken", TESTS["broken"], "ended", []))

    def test_nothing_was_sent(self):
        self.assertTrue(request.judge(self.root / "none", TESTS["proxy"], "failed: x", []))
        self.assertTrue(request.judge(self.root / "none", TESTS["broken"], "failed: x", []))

    def test_report(self):
        result = {"commit": "c", "runner": "1", "tests": []}
        with redirect_stdout(io.StringIO()) as printed:
            self.assertFalse(request.report(self.root, result, TESTS, ["proxy"]))
            self.assertFalse(request.report(self.root, {"refused": "not approved"}, TESTS, ["proxy"]))
        self.assertIn("not approved", printed.getvalue())

    def test_freezes_are_shown_even_if_the_test_is_good(self):
        self.results("proxy")
        ran = {"name": "proxy", "outcome": "ended", "left": [], "froze": 1}
        with redirect_stdout(io.StringIO()) as printed:
            result = {"commit": "c", "runner": "1", "tests": [ran]}
            self.assertTrue(request.report(self.root, result, TESTS, ["proxy"]))
        self.assertIn("froze 1 time(s)", printed.getvalue())

    def test_results_stay_in_their_folder(self):
        path = self.root / "r.zip"
        with zipfile.ZipFile(path, "w") as archive:
            archive.writestr("result.json", "{}")
            archive.writestr("../../evil", "x")
        self.assertEqual(request.unpack(path, self.root / "a/b/c"), {})
        self.assertFalse((self.root / "a/evil").exists())


if __name__ == "__main__":
    unittest.main()
