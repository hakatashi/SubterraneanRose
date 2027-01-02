#!/usr/bin/env python3
"""Ask the runner on the Windows PC to test a commit, wait for the results, and check them.

Usage: request.py [<test>...]    defaults to the four combinations with thcrap and thprac

The commit must have passed the CI. The person at the PC has to approve every request. See README.md.
"""

import argparse
import hashlib
import json
import secrets
import shutil
import subprocess
import sys
import threading
import time
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.append(str(HERE.parents[1] / "mod/scenarios"))
import run as scenarios

REPOSITORY = "hakatashi/SubterraneanRose"
ARTIFACTS = ("mod", "scenario", "sender")
DEFAULT_ROOT = Path("~/.local/share/subrose-runner")
MAX_UNPACKED = 1024 * 1024 * 1024
POLL = 5  # Seconds.
# For the playbacks, which run on this machine as in mod/scenarios/run.py. The limit is in seconds.
PLAYBACK = argparse.Namespace(speed=32, draw=False, limit=1200)
MOST_TESTS = 20  # As in src/job.rs.
PICTURES = (".bmp", ".png")  # thcrap changes the pictures of the game to PNG.
# What the check must say about a recorder that is not a DLL. Anything else is a problem.
BROKEN = {"the recorder was not running at the end", "the recorder wrote no log", "the sender did not run"}


def gh(path):
    return subprocess.run(["gh", "api", f"repos/{REPOSITORY}/{path}"], stdout=subprocess.PIPE, check=True).stdout


def find_run(commit):
    runs = json.loads(gh(f"actions/workflows/check.yml/runs?head_sha={commit}&status=success"))["workflow_runs"]
    if not runs:
        raise SystemExit(f"No successful CI run for {commit}. Push it, and wait for the CI")
    return max(runs, key=lambda r: r["id"])["id"]


def download(run, folder):
    found = json.loads(gh(f"actions/runs/{run}/artifacts?per_page=100"))["artifacts"]
    for name in ARTIFACTS:
        artifacts = [a for a in found if a["name"] == name and not a["expired"]]
        if not artifacts:
            raise SystemExit(f"The CI run has no artifact {name}. They are kept for 7 days")
        artifact = max(artifacts, key=lambda a: a["id"])
        data = gh(f"actions/artifacts/{artifact['id']}/zip")
        # The runner checks this too, but only after someone has approved.
        if f"sha256:{hashlib.sha256(data).hexdigest()}" != artifact["digest"]:
            raise SystemExit(f"{name}: the download is damaged")
        (folder / f"{name}.zip").write_bytes(data)


def choose(tests, names):
    """Return the names of the tests to run. Without any, these are all combinations with thcrap and thprac."""
    if unknown := set(names) - tests.keys():
        raise SystemExit(f"Not in this build: {', '.join(sorted(unknown))}. It has: {', '.join(tests)}")
    names = list(dict.fromkeys(names)) or [n for n, t in tests.items() if t.get("default")]
    # The runner ignores such a request without an answer.
    if not 1 <= len(names) <= MOST_TESTS:
        raise SystemExit(f"Choose 1 to {MOST_TESTS} tests, not {len(names)}")
    return names


def put(root, run, names):
    """Make a request, and return its ID, all tests of that build, and the names of those that will run."""
    job = f"{time.strftime('%Y%m%d-%H%M%S')}-{secrets.token_hex(4)}"
    queue = root / "queue"
    queue.mkdir(parents=True, exist_ok=True)
    # serve.py ignores a name with a dot, so it never sees a request that is not complete.
    new = queue / f"{job}.new"
    new.mkdir()
    try:
        download(run, new)
        # The runner takes them from there too, so this does not depend on what is checked out here.
        with zipfile.ZipFile(new / "scenario.zip") as archive:
            tests = json.loads(archive.read("tests.json"))
        names = choose(tests, names)
        # Better now than after a long test.
        if any(tests[n].get("playback") for n in names):
            scenarios.load_config()
            if not shutil.which("docker"):
                raise SystemExit("The replays of these tests are played back with Docker, which was not found")
        (new / "job.json").write_text(json.dumps({"id": job, "run": run, "tests": names}))
        new.rename(queue / job)
    except BaseException:
        shutil.rmtree(new, ignore_errors=True)
        raise
    return job, tests, names


def unpack(path, out):
    with zipfile.ZipFile(path) as archive:
        if sum(i.file_size for i in archive.infolist()) > MAX_UNPACKED:
            raise SystemExit("The results are too large")
        archive.extractall(out)  # Does not write outside of the folder.
    return json.loads((out / "result.json").read_text(encoding="utf-8"))


def check(out, test, outcome, left):
    """Return the problems of one test. `outcome` and `left` are what the runner says about it."""
    log = out / "run.log"
    printed = log.read_text(errors="replace") if log.exists() else ""
    problems = [] if outcome == "ended" else [f"the runner says: {outcome}"]
    problems += scenarios.check(out, test["steps"], printed, test["runs"], sender=True)
    if left:
        problems.append(f"still running after the game: {', '.join(left)}")
    # A test without the tools that it is about would be useless.
    driver = out / "driver.log"
    rows = [line.split("\t")[1:3] for line in driver.read_text().splitlines()] if driver.exists() else []
    for name, wanted in (("thcrap", test["route"] == "thcrap"), ("thprac", bool(test.get("thprac")))):
        if [name, "loaded" if wanted else "missing"] not in rows:
            problems.append(f"{name} was {'not ' if wanted else ''}there, or it is not known")
    for path in scenarios.records(out)[1:]:
        try:
            log = path.read_bytes()
            header = json.loads(log.split(b"\n")[0].split(b"\t")[2])
            route, tools = header["loader"]["route"], header["tools"]
        except (IndexError, KeyError, ValueError):
            continue  # Not a valid log, which is a problem already.
        if route != test["route"]:
            problems.append(f"{path.name} was recorded through {route}")
        if ("thprac" in tools) != bool(test.get("thprac")):
            problems.append(f"{path.name} has the tools {tools}")
        if test.get("thprac") and any(r.get("version", "-") == "-" for r in scenarios.thprac_rows(log) or [{}]):
            problems.append(f"{path.name} does not know the version of thprac")
    if not [p for p in (out / "snapshot").glob("*") if p.suffix in PICTURES]:
        problems.append("the game saved no picture")
    return problems or scenarios.check_replays(out)


def judge(out, test, outcome, left):
    problems = check(out, test, outcome, left)
    if not test.get("broken"):
        return problems
    # The loader and the game must run as usual, and the check must notice that nothing was recorded.
    unnoticed = [f"not noticed: {p}" for p in sorted(BROKEN - set(problems))]
    return unnoticed + [p for p in problems if p not in BROKEN]


def unpack_build(job, build):
    """Lay out the artifacts of a request as mod/scenarios/run.py wants them."""
    for name, folder in (("mod", build), ("scenario", build / "scenario")):
        with zipfile.ZipFile(job / f"{name}.zip") as archive:
            archive.extractall(folder)


def play_back(out, test, build):
    """Play the replays of a test to the end with Wine on this machine. Return the problems and the notes."""
    problems, notes = [], []
    for number, steps in enumerate(test.get("playback", [])):
        log = scenarios.records(out)[1 + number]
        end = "gameover" if scenarios.describe(log.read_bytes())[0].split()[1] == "gameover" else "unknown"
        session = (steps, [f"replay {end} -"])
        turn = out / f"playback-{number}"
        found, more = scenarios.play_back(
            scenarios.load_config(), build, out, turn, number, session, PLAYBACK, threading.Semaphore(1)
        )
        problems += found
        notes += more
    return problems, notes


def report(out, result, tests, names, build=None):
    """Print the results, and return whether all are good. The replays are played back if there is a build."""
    if "refused" in result:
        print(f"not run\t{result['refused']}")
        return False
    print(f"commit\t{result['commit']}\nrunner\t{result['runner']}")
    ran = {t["name"]: t for t in result["tests"]}
    good = True
    for name in names:
        problems = (
            judge(out / name, tests[name], ran[name]["outcome"], ran[name]["left"]) if name in ran else ["not run"]
        )
        notes = []
        if build and not problems:
            try:
                problems, notes = play_back(out / name, tests[name], build)
            except (OSError, ValueError) as e:  # The other tests have results too.
                problems = [f"playing back: {e}"]
        good &= not problems
        print(f"{'FAILED' if problems else 'ok'}\t{name}")
        # This happens without the MOD too. Much more often than usual, it may still be the fault of the MOD.
        if froze := ran.get(name, {}).get("froze"):
            print(f"\tnote: the game froze {froze} time(s) while loading, and was started again up to 2 times")
        for note in notes:
            print(f"\tnote: playing back: {note}")
        for problem in problems:
            print(f"\t{problem}")
    return good


def main():
    parser = argparse.ArgumentParser(description="Test a commit on the Windows PC.")
    parser.add_argument("tests", nargs="*", metavar="test", help="a name in tests.json of that commit")
    parser.add_argument("--commit", default="HEAD")
    parser.add_argument("--root", type=Path, default=DEFAULT_ROOT, help="the folder that is given to serve.py")
    parser.add_argument("--wait", type=int, default=4 * 3600, help="seconds until the request is taken back")
    args = parser.parse_args()
    root = args.root.expanduser().resolve()
    commit = subprocess.run(
        ["git", "rev-parse", "--verify", f"{args.commit}^{{commit}}"], stdout=subprocess.PIPE, text=True, check=True
    ).stdout.strip()

    job, tests, names = put(root, find_run(commit), args.tests)
    print(f"request\t{job}\nwaiting for the approval on the PC", flush=True)
    out = root / "results" / job
    results, until = root / "results" / f"{job}.zip", time.time() + args.wait
    try:
        # For the playbacks, because the request is deleted below. A test cannot have this name.
        unpack_build(root / "queue" / job, out / "build")
        while not results.exists():
            if time.time() > until:
                raise SystemExit("No results in time. The request was taken back")
            time.sleep(POLL)
    finally:
        shutil.rmtree(root / "queue" / job, ignore_errors=True)
    result = unpack(results, out)
    print(f"results\t{out}")
    return 0 if report(out, result, tests, names, out / "build") else 1


if __name__ == "__main__":
    sys.exit(main())
