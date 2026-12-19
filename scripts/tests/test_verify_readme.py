#!/usr/bin/env python3
"""Unit tests for scripts/verify-readme.py 60 KiB docs/ai/ guardrail and scripts/build-ai-context.py (Issue #162)."""
from __future__ import annotations

from contextlib import redirect_stderr, redirect_stdout
import importlib.util
import io
from pathlib import Path
import shutil
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]

VERIFY_SCRIPT = ROOT / "scripts" / "verify-readme.py"
VERIFY_SPEC = importlib.util.spec_from_file_location("verify_readme", VERIFY_SCRIPT)
assert VERIFY_SPEC is not None and VERIFY_SPEC.loader is not None
VERIFY_README = importlib.util.module_from_spec(VERIFY_SPEC)
sys.modules[VERIFY_SPEC.name] = VERIFY_README
VERIFY_SPEC.loader.exec_module(VERIFY_README)

BUILD_SCRIPT = ROOT / "scripts" / "build-ai-context.py"
BUILD_SPEC = importlib.util.spec_from_file_location("build_ai_context", BUILD_SCRIPT)
assert BUILD_SPEC is not None and BUILD_SPEC.loader is not None
BUILD_AI_CONTEXT = importlib.util.module_from_spec(BUILD_SPEC)
sys.modules[BUILD_SPEC.name] = BUILD_AI_CONTEXT
BUILD_SPEC.loader.exec_module(BUILD_AI_CONTEXT)


class VerifyReadmeAiSizeGuardrailTests(unittest.TestCase):
    def run_verify_cli(self, *extra_args: str) -> tuple[int, str, str]:
        out = io.StringIO()
        err = io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            code = VERIFY_README.main(list(extra_args))
        return code, out.getvalue(), err.getvalue()

    def populate_minimal_valid_ai_dir(self, ai_dir: Path) -> None:
        ai_dir.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(ROOT / "docs" / "ai" / "BOWFIN_CONTEXT.md", ai_dir / "BOWFIN_CONTEXT.md")
        (ai_dir / "decisions").mkdir(exist_ok=True)
        (ai_dir / "boundaries").mkdir(exist_ok=True)
        (ai_dir / "decisions" / "INDEX.md").write_text("# Decisions Index\n", encoding="utf-8")
        (ai_dir / "boundaries" / "INDEX.md").write_text("# Boundaries Index\n", encoding="utf-8")

    def test_live_repository_passes_under_60_kib_ceiling(self):
        self.assertEqual(VERIFY_README.MAX_AI_DOC_BYTES, 61_440)
        code, out, err = self.run_verify_cli()
        self.assertEqual(code, 0, out + err)
        self.assertEqual(err, "")
        self.assertIn("README local assets OK", out)
        self.assertIn("Canonical battery example OK", out)
        self.assertIn("AI context Markdown size check OK (19 files <= 61440 bytes)", out)

    def test_recursive_markdown_pass_including_exact_60_kib_boundary(self):
        with tempfile.TemporaryDirectory() as tmp:
            ai_dir = Path(tmp) / "ai"
            self.populate_minimal_valid_ai_dir(ai_dir)
            exact_boundary_file = ai_dir / "decisions" / "BD-exact-60kib.md"
            exact_boundary_file.write_bytes(b"a" * VERIFY_README.MAX_AI_DOC_BYTES)
            self.assertEqual(exact_boundary_file.stat().st_size, 61_440)

            code, out, err = self.run_verify_cli("--ai-dir", str(ai_dir))
            self.assertEqual(code, 0, out + err)
            self.assertIn("AI context Markdown size check OK (4 files <= 61440 bytes)", out)

    def test_over_60_kib_markdown_fails_recursively_with_actionable_error(self):
        cases = [
            ("top_level_md", Path("LANGUAGE_DECISIONS.md")),
            ("nested_decision_md", Path("decisions") / "BD-031-045.md"),
            ("nested_boundary_md", Path("boundaries") / "ARCHITECTURE-OVERSIZED.md"),
            ("uppercase_extension", Path("decisions") / "OVERSIZED.MD"),
        ]
        for label, rel_target in cases:
            with self.subTest(case=label):
                with tempfile.TemporaryDirectory() as tmp:
                    ai_dir = Path(tmp) / "ai"
                    self.populate_minimal_valid_ai_dir(ai_dir)
                    target = ai_dir / rel_target
                    target.parent.mkdir(parents=True, exist_ok=True)
                    target.write_bytes(b"x" * (VERIFY_README.MAX_AI_DOC_BYTES + 1))

                    code, out, err = self.run_verify_cli("--ai-dir", str(ai_dir))
                    self.assertEqual(code, 1)
                    self.assertIn("Oversized or invalid docs/ai/ Markdown files:", out)
                    self.assertIn(rel_target.as_posix(), out)
                    self.assertIn("61,441 bytes exceeds the 60 KiB (61,440 bytes)", out)
                    self.assertIn("docs/ai/decisions/", out)
                    self.assertIn("docs/ai/boundaries/", out)

    def test_excludes_local_top_level_ai_context_bundle_and_roundtrips_builder(self):
        with tempfile.TemporaryDirectory() as tmp:
            ai_copy = Path(tmp) / "ai"
            shutil.copytree(ROOT / "docs" / "ai", ai_copy)
            bundle_path = BUILD_AI_CONTEXT.build_bundle(ai_copy)
            self.assertEqual(bundle_path, ai_copy / "BOWFIN_AI_CONTEXT_BUNDLE.md")
            self.assertGreater(bundle_path.stat().st_size, VERIFY_README.MAX_AI_DOC_BYTES)

            bundle_text = bundle_path.read_text(encoding="utf-8")
            for expected_marker in [
                "<!-- BEGIN BOWFIN_CONTEXT.md -->",
                "<!-- BEGIN boundaries/CONTEXT-BED-026-037.md -->",
                "<!-- BEGIN DESIGN_PRINCIPLES.md -->",
                "<!-- BEGIN LANGUAGE_DECISIONS.md -->",
                "<!-- BEGIN decisions/INDEX.md -->",
                "<!-- BEGIN decisions/BD-001-015.md -->",
                "<!-- BEGIN decisions/BD-016-030.md -->",
                "<!-- BEGIN decisions/BD-031-040.md -->",
                "<!-- BEGIN decisions/BD-041-045.md -->",
                "<!-- BEGIN decisions/BED-031-035.md -->",
                "<!-- BEGIN ARCHITECTURE.md -->",
                "<!-- BEGIN boundaries/INDEX.md -->",
                "<!-- BEGIN boundaries/ARCHITECTURE-BED-018-027.md -->",
                "<!-- BEGIN boundaries/ARCHITECTURE-BED-028-035.md -->",
                "<!-- BEGIN TOOLCHAIN_CONSTRAINTS.md -->",
                "<!-- BEGIN OPEN_QUESTIONS.md -->",
            ]:
                self.assertIn(expected_marker, bundle_text)

            code, out, err = self.run_verify_cli("--ai-dir", str(ai_copy))
            self.assertEqual(code, 0, out + err)
            self.assertIn("AI context Markdown size check OK (19 files <= 61440 bytes)", out)

            # A nested file sharing the bundle filename must NOT bypass the 60 KiB cap.
            rogue_nested = ai_copy / "decisions" / "BOWFIN_AI_CONTEXT_BUNDLE.md"
            rogue_nested.write_bytes(b"z" * (VERIFY_README.MAX_AI_DOC_BYTES + 1))
            code_nested, out_nested, _ = self.run_verify_cli("--ai-dir", str(ai_copy))
            self.assertEqual(code_nested, 1)
            self.assertIn("decisions/BOWFIN_AI_CONTEXT_BUNDLE.md", out_nested)

    def test_rejects_symlinks_and_missing_ai_dir(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            missing_dir = tmp_path / "nonexistent_ai"
            checked, errors = VERIFY_README.check_ai_doc_sizes(missing_dir)
            self.assertEqual(checked, 0)
            self.assertTrue(any("does not exist or is not a regular directory" in e for e in errors))

            ai_dir = tmp_path / "ai"
            self.populate_minimal_valid_ai_dir(ai_dir)
            outside = tmp_path / "outside.md"
            outside.write_text("# Outside\n", encoding="utf-8")
            (ai_dir / "decisions" / "linked.md").symlink_to(outside)

            code, out, _ = self.run_verify_cli("--ai-dir", str(ai_dir))
            self.assertEqual(code, 1)
            self.assertIn("unexpected symlink file under docs/ai/", out)


if __name__ == "__main__":
    unittest.main()
