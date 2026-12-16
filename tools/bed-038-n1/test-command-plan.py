#!/usr/bin/env python3
"""Independently compare the inert planner with the frozen command vectors.

These are Python-only static/synthetic tests; they do not run any N1 command.
"""
from pathlib import Path
import runpy
import unittest

PLAN = runpy.run_path(str(Path(__file__).with_name('n1-command-plan.py')))['command']
ROOTS = ('compute', 'trap', 'short', 'wide_trap')
BASE_FLAGS = ('-C linker=/usr/bin/gcc-14 -C target-cpu=x86-64 '
              '-C relocation-model=pic -C code-model=small -C lto=off '
              '-C debuginfo=0 -C codegen-units=16 -C link-arg=-B/usr/bin/ '
              '-C link-arg=-Wl,--build-id=none -C link-arg=-Wl,-z,relro '
              '-C link-arg=-Wl,-z,now -C link-arg=-Wl,-z,nodynamic-undefined-weak')


def environment(profile):
    return {'HOME': '/work/n1/home', 'PATH': '/opt/n1-rust/bin:/usr/bin:/bin',
            'LC_ALL': 'C', 'LANG': 'C', 'TZ': 'UTC', 'SOURCE_DATE_EPOCH': '0',
            'CARGO_HOME': '/work/n1/cargo-home', 'TMPDIR': '/work/n1/tmp',
            'CARGO_NET_OFFLINE': 'true', 'CARGO_INCREMENTAL': '0', 'RUST_BACKTRACE': '0',
            'RUSTC': '/opt/n1-rust/bin/rustc', 'RUSTDOC': '/opt/n1-rust/bin/rustdoc',
            'CC': '/usr/bin/gcc-14', 'AR': '/usr/bin/x86_64-linux-gnu-ar',
            'CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER': '/usr/bin/gcc-14',
            'RUSTFLAGS': BASE_FLAGS, 'BOWFIN_N1_OUT': '/work/n1/' + profile}


class FrozenPlan(unittest.TestCase):
    def test_vectors_and_environment(self):
        for profile in ('dev', 'release'):
            with self.subTest(profile=profile):
                plan = PLAN(profile)
                commands = plan['commands']
                self.assertEqual(plan['status'], 'PLAN_ONLY_INCOMPLETE')
                self.assertEqual(plan['working_directory'], '/work/bowfin')
                self.assertEqual((plan['uid'], plan['gid'], plan['umask']), (0, 0, '022'))
                self.assertEqual(len(commands), 15)
                out = '/work/n1/' + profile
                target = '/work/target/' + profile
                env = environment(profile)
                cargo = ['/opt/n1-rust/bin/cargo', 'test', '--manifest-path',
                         '/work/bowfin/Cargo.toml', '--package', 'bowfin-compiler']
                common = ['--profile', profile, '--target', 'x86_64-unknown-linux-gnu',
                          '--locked', '--offline', '--target-dir', target]
                self.assertEqual(commands[0]['argv'], cargo + ['--test', 'bed_038_n1_emit'] + common
                                 + ['--', '--exact', 'bed_038_n1_emit', '--nocapture'])
                for i, root in enumerate(ROOTS):
                    opt, llc = commands[1+2*i:3+2*i]
                    self.assertEqual((opt['phase'], llc['phase']), ('llvm-opt', 'llvm-llc'))
                    self.assertEqual((opt['root'], llc['root']), (root, root))
                    self.assertEqual(opt['argv'], ['/usr/bin/opt-18', '-passes=default<O0>',
                        '-verify-each', '-S', f'{out}/{root}.generated.ll', '-o',
                        f'{out}/{root}.optimized.ll'])
                    self.assertEqual(llc['argv'], ['/usr/bin/llc-18', '-O=0',
                        '-mtriple=x86_64-pc-linux-gnu', '-mcpu=x86-64',
                        '-relocation-model=pic', '-code-model=small', '-filetype=obj',
                        f'{out}/{root}.optimized.ll', '-o', f'{out}/{root}.llvm.o'])
                    gcc = commands[9+i]
                    self.assertEqual((gcc['phase'], gcc['root']), ('c-gcc', root))
                    self.assertEqual(gcc['argv'], ['/usr/bin/gcc-14', '-B/usr/bin/',
                        '-std=gnu17', '-O0', '-m64', '-march=x86-64', '-mtune=generic',
                        '-fPIC', '-fno-common', '-fno-strict-aliasing', '-fvisibility=hidden',
                        '-fstack-protector-strong', '-fcf-protection=full', '-Wall', '-Wextra',
                        '-Wconversion', '-Werror', '-c', f'{out}/{root}.generated.c',
                        '-o', f'{out}/{root}.c.o'])
                objects = [f'{out}/{root}.{route}.o' for route in ('llvm', 'c') for root in ROOTS]
                link = commands[13]
                self.assertEqual(link['argv'], cargo + ['--test', 'bed_038_n1'] + common
                                 + ['--no-run', '--message-format=json'])
                self.assertEqual(link['ordered_native_objects'], objects)
                link_env = dict(env, RUSTFLAGS=BASE_FLAGS + ' ' +
                                ' '.join('-C link-arg=' + obj for obj in objects))
                self.assertEqual(link['environment'], link_env)
                for item in commands[:13] + commands[14:]:
                    self.assertEqual(item['environment'], env)
                self.assertEqual(commands[14]['argv'], ['<UNIQUE_CARGO_JSON_TEST_EXECUTABLE>',
                    '--exact', 'bed_038_n1_matrix', '--nocapture'])
                self.assertEqual(plan['pre_profile_empty_mode_0700'], ['/work/n1/home',
                    '/work/n1/cargo-home', '/work/n1/tmp', out, target])
                self.assertIn('UNIMPLEMENTED', plan['execution_gate'])


if __name__ == '__main__':
    unittest.main()
