import os
import subprocess
import tempfile
import unittest
import unittest.mock

import check_docs
import check_messages
import check_public
import check_versions

RULES = check_public.PUBLIC_RULES + check_public.parse_patterns("# comment\nsecret term\tsecret-?word\n")


class ScanTest(unittest.TestCase):
    def names(self, path, data):
        return " ".join(check_public.scan_file(path, data, RULES))

    def test_clean(self):
        self.assertEqual(self.names("a.md", b"%APPDATA%\\throse /home/runner/work 1.2.3.4"), "")

    def test_found(self):
        self.assertIn("secret term", self.names("a.md", b"x\nSecretWord"))
        self.assertIn("file name", self.names("secret-word.md", b""))
        self.assertIn("private IP", self.names("a.md", b"192.168" + b".1.2"))
        self.assertIn("user folder", self.names("a.md", b"/home" + b"/someone/x"))
        self.assertIn("user folder", self.names("a.md", b"C:\\Users" + b"\\someone"))

    def test_game_data(self):
        self.assertIn("extension", self.names("x/ST01.ECL", b""))
        self.assertIn("ECL", self.names("renamed.bin", b"SCPT\x01"))
        self.assertIn("too large", self.names("a.bin", b"\0" * (check_public.MAX_BYTES + 1)))

    def test_match_is_not_printed(self):
        self.assertNotIn("SecretWord", self.names("a.md", b"SecretWord"))

    def test_pattern_list_must_be_usable(self):
        for bad in ("", "# only a comment\n", "a line without a tab\n"):
            with self.assertRaises(SystemExit):
                check_public.parse_patterns(bad)

    def test_push_revs(self):
        self.assertEqual(check_public.push_revs(["refs/heads/a abc refs/heads/a 000\n"]), ["abc", "--not", "--remotes"])
        self.assertEqual(check_public.push_revs(["(delete) 0000 refs/heads/a abc\n"]), [])


class HistoryTest(unittest.TestCase):
    """Run the checks in a temporary repository, without the settings of the user."""

    def setUp(self):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        env = {k: v for k, v in os.environ.items() if k not in ("GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE")}
        env.update(GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1")
        patch = unittest.mock.patch.dict(os.environ, env, clear=True)
        patch.start()
        self.addCleanup(patch.stop)
        self.addCleanup(os.chdir, os.getcwd())
        os.chdir(d.name)
        self.git("init", "-q")

    def git(self, *args):
        subprocess.run(
            ["git", "-c", "user.name=t", "-c", "user.email=t@example.com", *args],
            check=True,
            stdout=subprocess.DEVNULL,
        )

    def commit(self, path, text, message):
        with open(path, "w") as f:
            f.write(text)
        self.git("add", "-A")
        self.git("commit", "-q", "-m", message)

    def test_removed_file_and_message(self):
        """Files deleted by a later commit and commit messages must be found too."""
        self.commit("日本語.txt", "secretword", "one")
        self.git("rm", "-q", "日本語.txt")
        self.git("commit", "-q", "-m", "remove secret-word")
        found = " ".join(check_public.scan_commits(["HEAD"], RULES))
        self.assertIn("日本語.txt:1", found)
        self.assertIn("message of commit", found)

    def test_gitleaks_with_colors(self):
        for setting in ("color.ui", "color.diff"):
            self.git("config", setting, "always")
        self.commit("a.txt", "nothing\n", "clean")
        self.assertTrue(check_public.gitleaks(["HEAD"]))
        # A made-up token, split so that the check does not find it in this file.
        self.commit("a.txt", "token = ghp_" + "x7Kq2Lm9Rt4Vb8Nc1Zd6Wf3Yh5Jg0PsAeUiO\n", "leak")
        self.assertFalse(check_public.gitleaks(["HEAD"]))


class DocsTest(unittest.TestCase):
    FILES = {"docs/design.md": "# 設計\n## 1. 概要\n### 1.1 目的\n", "README.md": ""}

    def check(self, path, text):
        return " ".join(check_docs.check(path, text, self.FILES.get))

    def test_ok(self):
        self.assertEqual(self.check("README.md", "[a](docs/design.md#1-概要) §1.1 [b](https://example.com/#x)"), "")

    def test_broken(self):
        self.assertIn("link target not found", self.check("README.md", "[a](nai.md)"))
        self.assertIn("heading not found", self.check("README.md", "[a](docs/design.md#nai)"))
        self.assertIn("§9", self.check("README.md", "§9"))
        self.assertIn("too large", self.check("mod/AGENTS.md", "x\n" * 101))


class MessagesTest(unittest.TestCase):
    def check(self, ja, en, zh):
        return " ".join(check_messages.check("m", {"ja": ja, "en": en, "zh-Hans": zh}))

    def test_ok(self):
        self.assertEqual(self.check({"a": "{{n}} x %{m}"}, {"a": "%{m} y {{n}}"}, {"a": "{{n}}%{m}"}), "")

    def test_broken(self):
        self.assertIn("zh-Hans.json not found", self.check({"a": "x"}, {"a": "x"}, None))
        self.assertIn("missing or empty in en", self.check({"a": "x"}, {}, {"a": "x"}))
        self.assertIn("missing or empty in zh-Hans", self.check({"a": "x"}, {"a": "x"}, {"a": " "}))
        self.assertIn("variables differ", self.check({"a": "{{n}}"}, {"a": "{{ n, number }}"}, {"a": "{{m}}"}))
        self.assertIn("variables differ", self.check({"a": "%{n}"}, {"a": "%{n}"}, {"a": "%{m}"}))


class VersionsTest(unittest.TestCase):
    def check(self, tools, manager):
        return " ".join(check_versions.check(tools, {"packageManager": manager}))

    def test_ok(self):
        self.assertEqual(self.check("nodejs 1.0.0\npnpm 2.0.0 # comment\n", "pnpm@2.0.0+sha512.abc"), "")

    def test_broken(self):
        self.assertIn("2.0.0 in .tool-versions but 2.0.1", self.check("nodejs 1.0.0\npnpm 2.0.0\n", "pnpm@2.0.1"))
        self.assertIn("nodejs must have", self.check("pnpm 2.0.0\n", "pnpm@2.0.0"))
        self.assertIn("packageManager", self.check("nodejs 1.0.0\npnpm 2.0.0\n", ""))


if __name__ == "__main__":
    unittest.main()
