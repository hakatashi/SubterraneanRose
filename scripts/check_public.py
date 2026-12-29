#!/usr/bin/env python3
"""公開してはならないものが、コミットに入っていないかを調べる。

使い方:
  check_public.py [<git rev-list の引数>...]   既定は HEAD(履歴全体)
  check_public.py --pre-push                   フック用。標準入力から、push する範囲を読む

途中のコミットで消したファイルも公開されるので、作業ツリーではなく履歴を見る。
公開してはならない語の一覧は、それ自体を公開できないので、環境変数 PRIVATE_PATTERNS(中身)か
git config subrose.privatePatterns(ファイルのパス)から読む。無ければ失敗にする。
見つけても、CI のログに残らないよう、該当した文字列は表示しない。
"""
import os
import re
import subprocess
import sys

MAX_BYTES = 2 * 1024 * 1024
GAME_EXT = {".dat", ".ecl", ".anm", ".std", ".msg", ".sht", ".bgm", ".exe", ".dll"}
GAME_MAGIC = {b"SCPT": "ECL", b"THA1": "ゲームのアーカイブ", b"MZ": "Windows の実行ファイル"}
PUBLIC_RULES = [
    ("プライベート IP アドレス",
     re.compile(r"(?<![\d.])(?:10(?:\.\d{1,3}){3}|172\.(?:1[6-9]|2\d|3[01])(?:\.\d{1,3}){2}|192\.168(?:\.\d{1,3}){2})(?![\d.])")),
    ("利用者のフォルダのパス", re.compile(r"/home/(?!runner\b)[a-z][\w-]*/|[A-Z]:\\+Users\\+(?!runneradmin\b)\w+", re.I)),
]
ZERO = re.compile(r"^0+$")


def git(*args, data=None):
    return subprocess.run(["git", *args], input=data, stdout=subprocess.PIPE, check=True).stdout


def parse_patterns(text):
    rules = []
    for line in text.splitlines():
        if not line.strip() or line.startswith("#"):
            continue
        name, sep, pattern = line.partition("\t")
        if not sep or not pattern:
            raise SystemExit("公開してはならない語の一覧に、形式の違う行がある")
        rules.append((name, re.compile(pattern, re.I)))
    if not rules:
        raise SystemExit("公開してはならない語の一覧が空")
    return rules


def load_patterns():
    text = os.environ.get("PRIVATE_PATTERNS")
    if not text:
        found = subprocess.run(["git", "config", "--type=path", "subrose.privatePatterns"], stdout=subprocess.PIPE, text=True)
        if found.returncode:
            raise SystemExit("公開してはならない語の一覧が無い。scripts/setup-hooks.sh を実行する")
        with open(found.stdout.strip(), encoding="utf-8") as f:
            text = f.read()
    return parse_patterns(text)


def scan_text(where, text, rules):
    return [f"{where}:{n}: {name}" for n, line in enumerate(text.splitlines(), 1)
            for name, rx in rules if rx.search(line)]


def scan_file(path, data, rules):
    found = scan_text(f"{path}(ファイル名)", path, rules)
    if os.path.splitext(path)[1].lower() in GAME_EXT:
        found.append(f"{path}: ゲームデータか実行ファイルの拡張子")
    found += [f"{path}: {kind}の中身" for magic, kind in GAME_MAGIC.items() if data.startswith(magic)]
    if len(data) > MAX_BYTES:
        found.append(f"{path}: 大きすぎる({len(data)} バイト)")
    return found + scan_text(path, data.decode("utf-8", "replace"), rules)


def scan_commits(revs, rules):
    found = []
    for commit in git("rev-list", *revs).decode().split():
        found += scan_text(f"コミット {commit[:10]} のメッセージ", git("log", "-1", "--format=%B", commit).decode("utf-8", "replace"), rules)
    objects = [line.partition(" ") for line in git("-c", "core.quotePath=false", "rev-list", "--objects", *revs).decode("utf-8", "replace").splitlines()]
    named = [(sha, path) for sha, _, path in objects if path]
    kinds = git("cat-file", "--batch-check=%(objecttype)", data="".join(f"{s}\n" for s, _ in named).encode()).decode().split()
    for (sha, path), kind in zip(named, kinds):
        if kind == "blob":
            found += scan_file(path, git("cat-file", "blob", sha), rules)
    return found


def gitleaks(revs):
    return subprocess.run(["gitleaks", "git", "--no-banner", "--redact", "--log-opts", " ".join(revs)]).returncode == 0


def push_revs(lines):
    """push で新しく公開されるコミットの範囲。消すだけの push なら空"""
    new = [f[1] for f in (line.split() for line in lines) if len(f) == 4 and not ZERO.match(f[1])]
    return new + ["--not", "--remotes"] if new else []


def main(args):
    revs = push_revs(sys.stdin) if args == ["--pre-push"] else (args or ["HEAD"])
    if not revs:
        return 0
    found = scan_commits(revs, PUBLIC_RULES + load_patterns())
    for f in found:
        print(f, file=sys.stderr)
    clean = gitleaks(revs)
    if found or not clean:
        print("公開してはならないものが見つかった。コミットの履歴から取り除くこと", file=sys.stderr)
        return 1
    print("公開してはならないものは見つからなかった")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
