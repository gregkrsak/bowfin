#!/usr/bin/env python3
"""Unit tests for scripts/verify-examples-spelling.py (BD014-M01, Issue #165 & PR166-M01)."""
from __future__ import annotations

from contextlib import redirect_stderr, redirect_stdout
import importlib.util
import io
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts" / "verify-examples-spelling.py"
SPEC = importlib.util.spec_from_file_location("verify_examples_spelling", SCRIPT)
assert SPEC is not None and SPEC.loader is not None
GUARD = importlib.util.module_from_spec(SPEC)
sys.modules[SPEC.name] = GUARD
SPEC.loader.exec_module(GUARD)


class VerifyExamplesSpellingTests(unittest.TestCase):
    def run_cli(self, examples_dir: Path, *, allow_custom_count: bool = True) -> tuple[int, str, str]:
        argv = ["--examples-dir", str(examples_dir)]
        if allow_custom_count:
            argv.append("--allow-custom-count")
        out = io.StringIO()
        err = io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            code = GUARD.main(argv)
        return code, out.getvalue(), err.getvalue()

    def test_valid_canonical_explicit_file_passes(self):
        source = (
            "// Compact words in comments are fine: fn mut &mut pub mod impl const Err(x)\n"
            '// Even after an unclosed quote in a comment: "unclosed fn mut Err(x)\n'
            "type Percent = range 0..100;\n"
            "record Battery { charge: Percent }\n"
            "public verified function consume(battery: &mutable Battery, amount: Percent)\n"
            "    requires amount <= battery.charge\n"
            "    ensures battery.charge == old(battery.charge) - amount\n"
            "{\n"
            "    battery.charge -= amount;\n"
            "}\n"
            "function fn_prefix_and_ErrorCode_names_are_allowed() -> Result<success: bool, failure: bool> {\n"
            "    let mutable immutable_flag = false;\n"
            "    return Error(immutable_flag);\n"
            "}\n"
        )
        self.assertTrue(GUARD.has_line_comment(source))
        self.assertEqual(list(GUARD.scan_compact_keywords(source)), [])
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            (tmp_path / "canonical.bow").write_text(source, encoding="utf-8")
            code, out, err = self.run_cli(tmp_path)
            self.assertEqual(code, 0, err)
            self.assertEqual(err, "")
            self.assertIn("1 examples/*.bow files checked; 0 compact keyword aliases in code", out)
            self.assertIn("1/1 contain // comments", out)

    def test_rejects_commentless_bow_files(self):
        cases = [
            "empty",
            "   \t\n\n",
            "function demo() -> bool {\n    return true;\n}\n",
            "type Percent = range 0..100;\nrecord Battery { charge: Percent }\n",
        ]
        for idx, source in enumerate(cases):
            with self.subTest(case=idx):
                text = "" if source == "empty" else source
                self.assertFalse(GUARD.has_line_comment(text))
                with tempfile.TemporaryDirectory() as tmp:
                    tmp_path = Path(tmp)
                    target = tmp_path / "commentless.bow"
                    target.write_text(text, encoding="utf-8")
                    code, out, err = self.run_cli(tmp_path)
                    self.assertEqual(code, 1)
                    self.assertEqual(out, "")
                    self.assertIn("Canonical example comment check failed", err)
                    self.assertIn("commentless.bow: missing `//` comment", err)

    def test_enforces_genuine_alphanumeric_line_comments(self):
        rejected_cases = [
            ("bare_slashes", "//\nfunction demo() -> bool {\n    return true;\n}\n"),
            ("whitespace_only", "//   \t  \nfunction demo() -> bool {\n    return true;\n}\n"),
            ("slashes_only", "////\nfunction demo() -> bool {\n    return true;\n}\n"),
            ("punctuation_only", "// ---\nfunction demo() -> bool {\n    return true;\n}\n"),
            (
                "quote_before_slashes",
                'function demo() -> bool {\n    let u = "https://bowfin.dev";\n    return true;\n}\n',
            ),
            (
                "block_comment_before_slashes",
                "function demo() -> bool {\n    /* block // prose */\n    return true;\n}\n",
            ),
        ]
        for label, source in rejected_cases:
            with self.subTest(rejected=label):
                self.assertFalse(GUARD.has_line_comment(source))
                with tempfile.TemporaryDirectory() as tmp:
                    tmp_path = Path(tmp)
                    (tmp_path / "vacuous.bow").write_text(source, encoding="utf-8")
                    code, out, err = self.run_cli(tmp_path)
                    self.assertEqual(code, 1)
                    self.assertEqual(out, "")
                    self.assertIn("Canonical example comment check failed", err)
                    self.assertIn("vacuous.bow: missing `//` comment", err)

        accepted_cases = [
            ("leading_prose", "// Leading prose comment.\nfunction demo() -> bool {\n    return true;\n}\n"),
            ("inline_prose", "function demo() -> bool {\n    return true; // inline prose\n}\n"),
        ]
        for label, source in accepted_cases:
            with self.subTest(accepted=label):
                self.assertTrue(GUARD.has_line_comment(source))
                with tempfile.TemporaryDirectory() as tmp:
                    tmp_path = Path(tmp)
                    (tmp_path / "commented.bow").write_text(source, encoding="utf-8")
                    code, out, err = self.run_cli(tmp_path)
                    self.assertEqual(code, 0, err)
                    self.assertEqual(err, "")
                    self.assertIn("1/1 contain // comments", out)

    def test_rejects_each_compact_keyword_alias(self):
        cases = [
            ("fn", "// header\nfn demo() -> bool {\n    return true;\n}\n"),
            ("mut", "// header\nfunction demo() -> bool {\n    let mut flag = true;\n    return flag;\n}\n"),
            ("mut", "// header\nfunction demo(flag: &mut bool) -> bool {\n    return *flag;\n}\n"),
            ("pub", "// header\npub function demo() -> bool {\n    return true;\n}\n"),
            ("mod", "// header\nmod internal {}\n"),
            ("impl", "// header\nimpl Battery {}\n"),
            ("const", "// header\nconst MAX_CHARGE: Percent = 100;\n"),
            (
                "Err",
                "// header\nfunction demo() -> Result<success: bool, failure: bool> {\n"
                "    return Err(false);\n"
                "}\n",
            ),
        ]
        for expected_token, source in cases:
            with self.subTest(token=expected_token, source=source):
                hits = list(GUARD.scan_compact_keywords(source))
                self.assertEqual([tok for _, _, tok in hits], [expected_token])
                with tempfile.TemporaryDirectory() as tmp:
                    tmp_path = Path(tmp)
                    (tmp_path / "bad.bow").write_text(source, encoding="utf-8")
                    code, out, err = self.run_cli(tmp_path)
                    self.assertEqual(code, 1)
                    self.assertEqual(out, "")
                    self.assertIn(f"compact keyword `{expected_token}`", err)
                    self.assertNotIn("missing `//` comment", err)

    def test_rejects_unclosed_quote_negative_lex_fail_fixture(self):
        fixture = '// negative lex-fail fixture\nlet bad = "unclosed; fn smuggled(x: &mut T) { let mut z = Err(x); }\n'
        hits = list(GUARD.scan_compact_keywords(fixture))
        self.assertEqual([tok for _, _, tok in hits], ["fn", "mut", "mut", "Err"])
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            (tmp_path / "lex_quote_fail.bow").write_text(fixture, encoding="utf-8")
            code, out, err = self.run_cli(tmp_path)
            self.assertEqual(code, 1)
            self.assertEqual(out, "")
            for tok in ("fn", "mut", "Err"):
                self.assertIn(f"compact keyword `{tok}`", err)

    def test_rejects_unexpected_subdirectory_and_nested_sources(self):
        valid = "// Valid canonical fixture.\nfunction ok() -> bool {\n    return true;\n}\n"
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            (tmp_path / "ok.bow").write_text(valid, encoding="utf-8")
            nested_dir = tmp_path / "nested"
            nested_dir.mkdir()
            code, out, err = self.run_cli(tmp_path)
            self.assertEqual(code, 1)
            self.assertEqual(out, "")
            self.assertIn("unexpected subdirectories", err)

            nested_bow = nested_dir / "hidden.bow"
            nested_bow.write_text(valid, encoding="utf-8")
            code, out, err = self.run_cli(tmp_path)
            self.assertEqual(code, 1)
            self.assertIn("hidden.bow", err)

            nested_klx = nested_dir / "legacy.klx"
            nested_klx.write_text(valid, encoding="utf-8")
            code, out, err = self.run_cli(tmp_path)
            self.assertEqual(code, 1)
            self.assertIn("legacy.klx", err)

    def test_rejects_top_level_klx_and_non_bow_files(self):
        valid = "// Valid canonical fixture.\nfunction ok() -> bool {\n    return true;\n}\n"
        for extra_name, expected_msg in [
            ("legacy.klx", "unexpected legacy .klx files"),
            ("README.txt", "unexpected non-.bow files"),
        ]:
            with self.subTest(extra_name=extra_name):
                with self.TemporaryDirectory() if hasattr(self, "TemporaryDirectory") else tempfile.TemporaryDirectory() as tmp:
                    tmp_path = Path(tmp)
                    (tmp_path / "ok.bow").write_text(valid, encoding="utf-8")
                    (tmp_path / extra_name).write_text(valid, encoding="utf-8")
                    code, out, err = self.run_cli(tmp_path)
                    self.assertEqual(code, 1)
                    self.assertEqual(out, "")
                    self.assertIn(expected_msg, err)

    def test_enforces_exact_corpus_count_and_checked_in_examples_pass(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            (tmp_path / "only_one.bow").write_text(
                "// Valid canonical fixture.\nfunction ok() -> bool {\n    return true;\n}\n",
                encoding="utf-8",
            )
            code, out, err = self.run_cli(tmp_path, allow_custom_count=False)
            self.assertEqual(code, 1)
            self.assertEqual(out, "")
            self.assertIn(f"expected {GUARD.EXPECTED_EXAMPLE_COUNT} examples/*.bow files", err)

        completed = subprocess.run(
            [sys.executable, str(SCRIPT)],
            cwd=ROOT,
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(completed.returncode, 0, completed.stderr)
        self.assertIn(
            "75 examples/*.bow files checked; 0 compact keyword aliases in code; 75/75 contain // comments",
            completed.stdout,
        )


if __name__ == "__main__":
    unittest.main()
