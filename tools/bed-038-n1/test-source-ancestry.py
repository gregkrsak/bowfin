#!/usr/bin/env python3
"""Synthetic controls for the FA1 candidate ancestry observation only."""
import contextlib
import importlib.util
import io
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

spec = importlib.util.spec_from_file_location('n1_verify_source', Path(__file__).with_name('verify-source.py'))
verify = importlib.util.module_from_spec(spec)
spec.loader.exec_module(verify)


class AncestryControls(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix='n1-source-ancestry-')
        self.addCleanup(self.temp.cleanup)
        self.repo = Path(self.temp.name) / 'source'
        self.repo.mkdir()
        self.git('init', '-q')
        self.git('config', 'user.name', 'N1 test')
        self.git('config', 'user.email', 'n1@example.invalid')
        cargo = self.repo / 'compiler/Cargo.toml'
        cargo.parent.mkdir()
        cargo.write_bytes(b'[package]\nname = "baseline"\n')
        self.git('add', '.')
        self.git('commit', '-qm', 'baseline')
        self.baseline = self.git('rev-parse', 'HEAD').strip()
        self.baseline_tree = self.git('rev-parse', 'HEAD^{tree}').strip()
        cargo.write_bytes(cargo.read_bytes() +
            b'\n[[test]]\nname = "bed_038_n1_emit"\npath = "tests/bed_038_n1_emit.rs"\n'
            b'\n[[test]]\nname = "bed_038_n1"\npath = "tests/bed_038_n1.rs"\n')
        self.git('add', '.')
        self.git('commit', '-qm', 'candidate')
        self.candidate = self.git('rev-parse', 'HEAD').strip()
        self.tree = self.git('rev-parse', 'HEAD^{tree}').strip()
        self.old_baseline, self.old_tree = verify.BASELINE, verify.BASE_TREE
        verify.BASELINE, verify.BASE_TREE = self.baseline, self.baseline_tree
        self.addCleanup(self.restore_baseline)

    def restore_baseline(self):
        verify.BASELINE, verify.BASE_TREE = self.old_baseline, self.old_tree

    def git(self, *args, input=None):
        result = subprocess.run(['/usr/bin/git', '-C', str(self.repo), *args], input=input,
            stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=True)
        return result.stdout.decode()

    def run_verifier(self, candidate):
        old_argv = sys.argv
        sys.argv = ['verify-source.py', str(self.repo), candidate, self.tree]
        try:
            with contextlib.redirect_stdout(io.StringIO()) as output:
                verify.main()
            return output.getvalue()
        finally:
            sys.argv = old_argv

    def orphan_with_candidate_tree(self):
        orphan = self.git('commit-tree', self.tree, input=b'orphan\n').strip()
        self.git('update-ref', 'HEAD', orphan)
        return orphan

    def test_genuine_descendant_passes_byte_and_ancestry_observation(self):
        self.assertIn('"readonly_proven":false', self.run_verifier(self.candidate))

    def test_annotated_tag_is_not_a_candidate_commit(self):
        self.git('tag', '-a', 'candidate-tag', '-m', 'annotated candidate', self.candidate)
        tag = self.git('rev-parse', 'refs/tags/candidate-tag').strip()
        self.assertEqual(self.git('rev-parse', tag + '^{tree}').strip(), self.tree)
        with self.assertRaisesRegex(ValueError, 'candidate object is not a commit'):
            self.run_verifier(tag)

    def test_repository_fsmonitor_is_not_executed_by_verifier(self):
        marker = self.repo.parent / 'monitor-ran'
        hook = self.repo.parent / 'malicious-fsmonitor'
        hook.write_text('#!/bin/sh\nprintf invoked > "' + str(marker) + '"\nexit 1\n')
        hook.chmod(0o755)
        self.git('config', 'core.fsmonitor', str(hook))
        # Show that the repository-local configuration is effective without
        # the verifier's per-command override, then remove only our marker.
        self.git('status', '--porcelain=v1')
        self.assertTrue(marker.exists())
        marker.unlink()
        self.assertIn('"readonly_proven":false', self.run_verifier(self.candidate))
        self.assertFalse(marker.exists())

    def test_replace_ref_cannot_manufacture_ancestry(self):
        orphan = self.orphan_with_candidate_tree()
        replacement = self.git('commit-tree', self.tree, '-p', self.baseline,
                               input=b'replacement\n').strip()
        self.git('replace', orphan, replacement)
        self.git('merge-base', '--is-ancestor', self.baseline, orphan)
        with self.assertRaisesRegex(ValueError, 'baseline ancestry unproved'):
            self.run_verifier(orphan)

    def test_legacy_graft_file_cannot_manufacture_ancestry(self):
        orphan = self.orphan_with_candidate_tree()
        (self.repo / '.git/info/grafts').write_text(orphan + ' ' + self.baseline + '\n')
        self.git('merge-base', '--is-ancestor', self.baseline, orphan)
        with self.assertRaisesRegex(ValueError, 'git graft metadata present'):
            self.run_verifier(orphan)


if __name__ == '__main__':
    unittest.main()
