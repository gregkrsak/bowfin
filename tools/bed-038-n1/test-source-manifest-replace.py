#!/usr/bin/env python3
"""Synthetic tree-replacement control for source-manifest candidate binding."""
import importlib.util
from pathlib import Path
import subprocess
import tempfile
import unittest

spec = importlib.util.spec_from_file_location(
    'n1_source_manifest', Path(__file__).with_name('make-source-manifest.py'))
manifest = importlib.util.module_from_spec(spec)
spec.loader.exec_module(manifest)


class TreeReplacementControls(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix='n1-manifest-replace-')
        self.addCleanup(self.temp.cleanup)
        self.repo = Path(self.temp.name)
        self.git('init', '-q')
        self.git('config', 'user.name', 'N1 test')
        self.git('config', 'user.email', 'n1@example.invalid')
        (self.repo / 'source.bow').write_bytes(b'original\n')
        self.git('add', 'source.bow')
        self.git('commit', '-qm', 'candidate')
        self.candidate = self.git('rev-parse', 'HEAD')
        self.tree = self.git('rev-parse', 'HEAD^{tree}')

    def git(self, *args):
        return subprocess.run(['/usr/bin/git', '-C', str(self.repo), *args],
                              check=True, stdout=subprocess.PIPE,
                              stderr=subprocess.PIPE).stdout.decode().strip()

    def test_real_tree_and_bytes_pass(self):
        data = manifest.build(self.repo, self.candidate, self.tree)
        self.assertIn(b'F\tsource.bow\t644\t', data)

    def test_annotated_tag_is_not_candidate_commit(self):
        self.git('tag', '-a', 'candidate-tag', '-m', 'tag', self.candidate)
        tag = self.git('rev-parse', 'candidate-tag^{tag}')
        self.assertEqual(self.git('rev-parse', tag + '^{tree}'), self.tree)
        with self.assertRaisesRegex(ValueError, 'candidate object is not a commit'):
            manifest.build(self.repo, tag, self.tree)

    def test_replaced_tree_cannot_change_manifest_under_original_tree_id(self):
        (self.repo / 'source.bow').write_bytes(b'altered\n')
        self.git('add', 'source.bow')
        replacement_tree = self.git('write-tree')
        self.assertNotEqual(replacement_tree, self.tree)
        self.git('replace', self.tree, replacement_tree)
        # An unprotected rev-parse still reports the original tree identity;
        # ordinary ls-tree reads the replacement contents instead.
        self.assertEqual(self.git('rev-parse', self.candidate + '^{tree}'), self.tree)
        self.assertEqual(self.git('ls-tree', self.candidate, 'source.bow'),
                         self.git('ls-tree', replacement_tree, 'source.bow'))
        with self.assertRaisesRegex(ValueError, 'source file changed or mismatches candidate blob'):
            manifest.build(self.repo, self.candidate, self.tree)


if __name__ == '__main__':
    unittest.main()
