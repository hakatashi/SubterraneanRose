#!/usr/bin/env python3
"""Play scenarios with the real game in a container, and check that the results are the same every time.

Usage: run.py [<scenario>...]     defaults to all scenarios
The setup and the steps are described in docs/procedures/scenarios-on-wine.md.
"""

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import rpy
from compare import compare

HERE = Path(__file__).resolve().parent
sys.path.append(str(HERE.parents[1] / "packages/event-format"))
from test_event_format import read_log  # The strict reader of the format.

SHA256 = {"th11.exe": "2978b17f6184d100d249d4311348dd30c5c32ec75c014b667a525b797d3d8813"}
MAX_STARTS = 4
CRASH = "exit 0xc0000005"
EXITS = {"close": "exit 0x0", "kill": "exit 0x9", "crash": "exit 0x3"}
UNFINISHED = ("kill", "crash")  # Steps after which the log has no end.
PLAYBACK = "replay replay-end close"

# Each scenario is a list of sessions. A session is one start of the game. If there are two,
# the second plays back the replay that the first one saved.
SCENARIOS = {
    "full": ["god start ending title:save start until:1:300 pause:title close"],
    "extra": ["god extra clear:save clear:title close"],
    "extra-continue": ["extra over:continue until:7:900 pause:title close"],
    "practice": ["god practice:1 clear:title close"],
    "replay": ["start over:save over:title close", "replay replay-end close"],
    "replay-practice": ["god practice:1 clear:save clear:title close", "god replay replay-end close"],
    "gameover": ["start over:title close"],
    "practice-gameover": ["practice:1 clear:retry until:1:300 pause:title close"],
    "retry": ["start until:1:600 pause:retry until:1:900 over:retry until:1:300 pause:title close"],
    "continue": ["start over:continue until:1:600 pause:title close"],
    "continue-stage2": [
        "god start until:2:300 mortal over:continue until:2:600 pause:retry until:1:300 pause:title close"
    ],
    "bomb-replay": ["practice:2 until:2:300 bomb:3 clear:save clear:title close", "replay replay-end close"],
    **{f"bomb-{i}": [f"shot:{i} practice:2 until:2:300 bomb:3 until:2:4000 pause:title close"] for i in range(1, 6)},
    "cheats": [
        "start until:1:100 cheat:lives until:1:200 uncheat:lives cheat:power until:1:300 uncheat:power "
        + "cheat:time until:1:400 uncheat:time cheat:bomb until:1:500 uncheat:bomb until:1:600 pause:title close"
    ],
    "quit": ["start until:1:900 pause:title close"],
    "pause-save": ["start until:1:900 pause:save close"],
    "close": ["start until:1:900 close"],
    "kill": ["start until:1:900 kill"],
    "crash": ["start until:1:900 crash"],
}

# The runs in the logs of each session: the kind, how it ended, and what was chosen in the menu.
RUNS = {
    "full": [["full clear -", "full title title"]],
    "extra": [["full clear title"]],
    "extra-continue": [["full gameover continue", "full title title"]],
    "practice": [["practice clear title"]],
    "replay": [["full gameover title"], ["replay gameover -"]],
    "replay-practice": [["practice clear title"], ["replay unknown -"]],
    "gameover": [["full gameover title"]],
    "practice-gameover": [["practice gameover retry", "practice title title"]],
    "retry": [["full retry retry", "full gameover retry", "full title title"]],
    "continue": [["full gameover continue", "full title title"]],
    "continue-stage2": [["full gameover continue", "continued retry retry", "full title title"]],
    "bomb-replay": [["practice gameover title"], ["replay gameover -"]],
    **{f"bomb-{i}": [["practice title title"]] for i in range(1, 6)},
    "cheats": [["full title title"]],
    "quit": [["full title title"]],
    "pause-save": [["full title title"]],
    "close": [["full exit -"]],
    "kill": [["full - -"]],
    "crash": [["full - -"]],
}

# The replays of the recorder that are played back afterwards: the number of the run in the first session, the steps,
# and the run that the playback must give. What the play did with the code that decides hits has to be done again.
PLAYBACKS = {
    "full": [(0, "god " + PLAYBACK, "replay unknown -")],
    "extra": [(0, "god " + PLAYBACK, "replay unknown -")],
    "extra-continue": [(0, PLAYBACK, "replay gameover -"), (1, PLAYBACK, "replay unknown -")],
    "practice": [(0, "god " + PLAYBACK, "replay unknown -")],
    "gameover": [(0, PLAYBACK, "replay gameover -")],
    "practice-gameover": [(0, PLAYBACK, "replay gameover -"), (1, PLAYBACK, "replay unknown -")],
    "retry": [(0, PLAYBACK, "replay unknown -"), (1, PLAYBACK, "replay gameover -")],
    "continue-stage2": [
        (0, "god replay until:2:300 mortal replay-end close", "replay gameover -"),
        (1, PLAYBACK, "replay unknown -"),
    ],
    "quit": [(0, PLAYBACK, "replay unknown -")],
    "pause-save": [(0, PLAYBACK, "replay unknown -")],
    "close": [(0, PLAYBACK, "replay unknown -")],
    "kill": [(0, PLAYBACK, "replay unknown -")],
    "crash": [(0, PLAYBACK, "replay unknown -")],
}


def load_config():
    path = Path(os.environ.get("THROSE_SCENARIO_CONFIG", "~/.config/throse/scenarios.json")).expanduser()
    if not path.exists():
        raise SystemExit(f"{path} not found. See docs/procedures/scenarios-on-wine.md")
    config = json.loads(path.read_text(encoding="utf-8"))
    missing = {"image", "game", "prefix", "output"} - config.keys()
    if missing:
        raise SystemExit(f"{path}: missing {', '.join(sorted(missing))}")
    for key in ("game", "prefix", "output"):
        config[key] = Path(config[key]).expanduser().resolve()
    return config


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def play(config, build, steps, out, replay, options):
    """Run one session, and return what the launcher printed."""
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir(parents=True)
    name = f"throse-scenario-{os.getpid()}-{'-'.join(out.parts[-4:])}"
    mounts = {
        config["game"]: "/src/game",
        config["prefix"]: "/src/prefix",
        build: "/src/build",
        HERE / "inside.sh": "/src/inside.sh",
    }
    if replay:
        mounts[replay] = "/src/replay"
    command = [
        "docker",
        "run",
        "--rm",
        "--name",
        name,
        "--network",
        "none",
        "--cpus",
        "3",
        "--memory",
        "4g",
        "--user",
        f"{os.getuid()}:{os.getgid()}",
        "--tmpfs",
        "/work:exec,mode=1777,size=1500m",
    ]
    for source, target in mounts.items():
        command += ["-v", f"{source}:{target}:ro"]
    # The recorder writes to the file once per second of real time, so at a high speed a kill would lose most of the run.
    speed = min(options.speed, 1) if steps.endswith(UNFINISHED) else options.speed
    command += [
        "-v",
        f"{out}:/out",
        "-e",
        f"THROSE_SCENARIO={steps}",
        "-e",
        f"THROSE_SCENARIO_SPEED={speed}",
        "-e",
        f"THROSE_SCENARIO_DRAW={int(options.draw)}",
        "-e",
        f"LIMIT={options.limit}",
        "--entrypoint",
        "bash",
        config["image"],
        "/src/inside.sh",
    ]
    with open(out / "run.log", "wb") as log:
        try:
            subprocess.run(
                command, stdin=subprocess.DEVNULL, stdout=log, stderr=log, timeout=options.limit + 120, check=False
            )
        except subprocess.TimeoutExpired:
            subprocess.run(["docker", "kill", name], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=False)
            log.write(b"timeout\n")
    return (out / "run.log").read_text(errors="replace")


def check(out, steps, printed, runs, sender=False):
    """Return the problems of one session. `runs` is a list of RUNS. `sender` tells if the sender was there."""
    log = out / "driver.log"
    rows = [line.split("\t") for line in log.read_text().splitlines()] if log.exists() else []
    done = [r[2] for r in rows if r[1] == "done"]
    steps = steps.split()
    problems = []
    if done != steps:
        problems.append(f"stopped at step {steps[min(len(done), len(steps) - 1)]}")
    if EXITS[steps[-1]] not in printed.splitlines():
        problems.append(f"the game did not end as expected: {' '.join(printed.split()) or 'nothing printed'}")
    if ["recorder", "loaded"] not in [r[1:] for r in rows]:
        problems.append("the recorder was not running at the end")
    # The loader makes the folder and counts the start, and the recorder clears the count once the game runs.
    starts = out / "throse" / "starts"
    if not starts.is_dir():
        problems.append("the loader did not run")
    elif any(starts.iterdir()):
        problems.append("the recorder did not report a healthy start")
    # Without a token this is all it leaves, but it does so even if there is nothing to send.
    if sender and not (out / "throse" / "sender.lock").exists():
        problems.append("the sender did not run")
    logs = records(out)[1:]
    if not logs:
        problems.append("the recorder wrote no log")
    readable = True
    for path in logs:
        read = read_log(path.read_bytes())
        if read["status"] != "ok" or read["skipped"]:
            problems.append(f"{path.name} is not a valid event log: {read}")
            readable = False
    if not readable:
        return problems
    found = [describe(path.read_bytes()) for path in logs]
    if [run for run, _, _ in found] != runs:
        problems.append(f"the runs are {[run for run, _, _ in found]}, not {runs}")
    before = None
    for run, run_id, previous in found:
        if previous != before:
            problems.append(f"{run_id} continues {previous}, not {before}")
        before = run_id if run.endswith(" continue") else None
    bombs = sum(int(s.split(":")[1]) for s in steps if s.startswith("bomb:"))
    recorded = sum(path.read_bytes().count(b"\nbomb\t") for path in logs)
    if bombs != recorded and "replay" not in steps:
        problems.append(f"{recorded} bombs were recorded, not {bombs}")
    wanted = {s.split(":")[1] for s in steps if s.startswith("cheat:")} | {"invincible" for s in steps if s == "god"}
    seen = set().union(*(cheats(path.read_bytes()) for path in logs))
    if seen != wanted:
        problems.append(f"the cheats are {sorted(seen)}, not {sorted(wanted)}")
    return problems


def thprac_rows(log):
    """Return what the log says about thprac: a dictionary for each row."""
    rows = [line.split("\t") for line in log.decode("utf-8", "replace").split("\n")]
    return [dict(c.split("=", 1) for c in r[2:]) for r in rows if r[:2] == ["tool", "thprac"]]


def cheats(log):
    """Return the names of the cheats that the log has seen, or could not tell."""
    return {k for row in thprac_rows(log) for k, v in row.items() if k != "version" and v != "0"}


def describe(log):
    """Return the run of a log as in RUNS, its ID, and the ID of the run before a continue."""
    first, *lines = log.decode("utf-8", "replace").split("\n")
    header = json.loads(first.split("\t")[2])
    last = {"end": "-", "choice": "-"} | dict(line.split("\t")[:2] for line in lines if "\t" in line)
    return f"{header['kind']} {last['end']} {last['choice']}", header["run"], header.get("previous")


def auto_replay(log):
    """Return the path of the replay that the recorder should have saved with a log, and whether it is complete."""
    _, end, _ = describe(log.read_bytes())[0].split(" ")
    complete = end not in ("exit", "-")
    return log.with_suffix(".rpy" if complete else ".partial.rpy"), complete


def check_replays(out):
    """Return the problems of the replays that the recorder has saved in one session."""
    expected, problems = set(), []
    for log in records(out)[1:]:
        if describe(log.read_bytes())[0].startswith("replay "):
            continue
        path, _ = auto_replay(log)
        expected.add(path)
        try:
            rpy.read(path.read_bytes())
        except (OSError, ValueError) as e:
            problems.append(f"{path.name}: {e}")
    others = {p for p in (out / "throse").rglob("*") if ".rpy" in p.name} - expected
    problems += [f"{p.name} should not be there" for p in sorted(others)]
    # In the scenarios that save a replay in the game, this is always the one of the first run.
    saved = out / "replay" / "th11_01.rpy"
    if not problems and expected and saved.exists():
        ours = auto_replay(records(out)[1])[0]
        problems += [f"{ours.name}: {d}" for d in rpy.differences(ours.read_bytes(), saved.read_bytes())]
    return problems


def compare_replays(a, b):
    """Compare the replays of two sessions with the same steps. How many frames a partial one has is up to chance."""
    found = []
    for log_a, log_b in zip(records(a)[1:], records(b)[1:], strict=True):
        if describe(log_a.read_bytes())[0].startswith("replay "):
            continue
        (path_a, complete), (path_b, _) = auto_replay(log_a), auto_replay(log_b)
        if complete and not rpy.same_play(path_a.read_bytes(), path_b.read_bytes()):
            found.append(f"{path_a} and {path_b} are different")
    return found


def records(session):
    """The records to compare: what the driver saw, and the logs of the recorder in the order of their IDs."""
    return [session / "trace.log"] + sorted((session / "throse").rglob("*.log"))


def compare_sessions(a, b, mode):
    a, b = records(a), records(b)
    if len(a) != len(b):
        return [f"different number of records: {len(a) - 1} / {len(b) - 1}"]
    found = []
    for x, y in zip(a, b):
        try:
            found += [f"{x} and {y}: {d}" for d in compare(x.read_bytes(), y.read_bytes(), mode)]
        except (OSError, ValueError) as e:
            found.append(f"{x} and {y}: {e}")
    return found


def run_turn(config, build, folder, sessions, options, slots, replay=None):
    """Play all sessions once, each with the runs that are expected. Return the problems and the notes."""
    notes = []
    for i, (steps, runs) in enumerate(sessions, 1):
        out = folder / str(i)
        # th11 sometimes crashes on Wine while it reads its data, with or without our DLLs.
        for start in range(1, MAX_STARTS + 1):
            with slots:
                printed = play(config, build, steps, out, replay, options)
            trace = out / "trace.log"
            played = trace.exists() and trace.read_bytes().count(b"\n") > 1
            if CRASH not in printed.splitlines() or played or start == MAX_STARTS:
                break
            notes.append(f"{folder.name}/{i}: crashed before the first stage, started again")
            shutil.move(out, out.with_name(f"{i}-crash{start}"))
        problems = check(out, steps, printed, runs, (build / "throse-sender.exe").exists())
        problems = problems or check_replays(out)
        if problems:
            return [f"{folder.name}/{i}: {p}" for p in problems], notes
        replay = out / "replay"
    return [], notes


def play_back(config, build, played, turn, number, session, options, slots):
    """Play a replay that the recorder has saved in the folder of a session, and compare the records."""
    log = records(played)[1 + number]
    path, complete = auto_replay(log)
    replay = turn / "replay"
    replay.mkdir(parents=True)
    shutil.copy(path, replay / "th11_01.rpy")
    problems, notes = run_turn(config, build, turn, [session], options, slots, replay)
    if not problems:
        playback = records(turn / "1")[1]
        found = compare(log.read_bytes(), playback.read_bytes(), "replay" if complete else "partial")
        problems = [f"{path} and its playback {playback}: {d}" for d in found]
    return problems, notes


def run_scenario(config, build, folder, options, slots):
    """Play a scenario twice, and compare. Return the problems, the notes and the time."""
    begun = time.time()
    sessions = SCENARIOS[folder.name]
    expected = list(zip(sessions, RUNS[folder.name], strict=True))
    first, second = folder / "1", folder / "2"
    with ThreadPoolExecutor(2) as pool:
        turns = list(pool.map(lambda t: run_turn(config, build, t, expected, options, slots), (first, second)))
    problems, notes = turns[0][0] + turns[1][0], turns[0][1] + turns[1][1]
    if not problems:
        for i, steps in enumerate(sessions, 1):
            mode = "killed" if steps.endswith(UNFINISHED) else "same"
            problems += compare_sessions(first / str(i), second / str(i), mode)
            problems += compare_replays(first / str(i), second / str(i))
        if len(sessions) == 2:
            for turn in (first, second):
                problems += compare_sessions(turn / "1", turn / "2", "replay")
    if not problems:
        for number, steps, expected_run in PLAYBACKS.get(folder.name, []):
            turn = folder / f"playback-{number}"
            found, more = play_back(config, build, first / "1", turn, number, (steps, [expected_run]), options, slots)
            problems += found
            notes += more
    return problems, notes, time.time() - begun


def main():
    parser = argparse.ArgumentParser(description="Play scenarios with the real game.")
    parser.add_argument("scenarios", nargs="*", metavar="scenario", help=", ".join(SCENARIOS))
    parser.add_argument("--build", type=Path, default=HERE.parent / "build", help="folder of the DLLs to test")
    parser.add_argument("--speed", type=float, default=32, help="how many times faster than real time")
    parser.add_argument("--draw", action="store_true", help="draw the screen, to look at screen.jpg; much slower")
    parser.add_argument("--limit", type=int, default=1200, help="seconds until a session is stopped")
    parser.add_argument("--jobs", type=int, default=2, help="games to run at the same time")
    args = parser.parse_args()
    unknown = set(args.scenarios) - SCENARIOS.keys()
    if unknown:
        parser.error(f"unknown scenario: {', '.join(sorted(unknown))}")
    names = list(dict.fromkeys(args.scenarios)) or list(SCENARIOS)

    config, build = load_config(), args.build.resolve()
    for file, expected in SHA256.items():
        if sha256(config["game"] / file) != expected:
            raise SystemExit(f"{file} is not the supported version")
    for file in ("dinput8.dll", "throse.dll"):
        print(f"{file}\t{sha256(build / file)}")
    root = config["output"] / f"{time.strftime('%Y%m%d-%H%M%S')}-{os.getpid()}"
    print(f"results\t{root}", flush=True)

    failed = False
    slots = threading.Semaphore(args.jobs)
    with ThreadPoolExecutor(len(names)) as pool:
        futures = [(n, pool.submit(run_scenario, config, build, root / n, args, slots)) for n in names]
        for name, future in futures:
            problems, notes, seconds = future.result()
            failed |= bool(problems)
            print(f"{'FAILED' if problems else 'ok'}\t{name}\t{seconds:.0f}s", flush=True)
            for line in problems + [f"note: {n}" for n in notes]:
                print(f"\t{line}", flush=True)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
