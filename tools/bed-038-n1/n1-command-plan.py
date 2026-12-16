#!/usr/bin/env python3
"""Render the frozen FC6 8.3 command vectors; never launch them.

This is a static planning tool, not the missing material/custody/entry gate.
The executable path in the final command is a Cargo-JSON selection placeholder.
"""
import argparse
import json
import sys

ROOTS=('compute','trap','short','wide_trap')
COMMON_RUSTFLAGS=' '.join((
    '-C linker=/usr/bin/gcc-14', '-C target-cpu=x86-64',
    '-C relocation-model=pic', '-C code-model=small', '-C lto=off',
    '-C debuginfo=0', '-C codegen-units=16', '-C link-arg=-B/usr/bin/',
    '-C link-arg=-Wl,--build-id=none', '-C link-arg=-Wl,-z,relro',
    '-C link-arg=-Wl,-z,now', '-C link-arg=-Wl,-z,nodynamic-undefined-weak',
))
ENV={
    'HOME':'/work/n1/home', 'PATH':'/opt/n1-rust/bin:/usr/bin:/bin',
    'LC_ALL':'C', 'LANG':'C', 'TZ':'UTC', 'SOURCE_DATE_EPOCH':'0',
    'CARGO_HOME':'/work/n1/cargo-home', 'TMPDIR':'/work/n1/tmp',
    'CARGO_NET_OFFLINE':'true', 'CARGO_INCREMENTAL':'0', 'RUST_BACKTRACE':'0',
    'RUSTC':'/opt/n1-rust/bin/rustc', 'RUSTDOC':'/opt/n1-rust/bin/rustdoc',
    'CC':'/usr/bin/gcc-14', 'AR':'/usr/bin/x86_64-linux-gnu-ar',
    'CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER':'/usr/bin/gcc-14',
    'RUSTFLAGS':COMMON_RUSTFLAGS,
}


def command(profile):
    out='/work/n1/'+profile
    target='/work/target/'+profile
    env={**ENV,'BOWFIN_N1_OUT':out}
    commands=[]
    commands.append({'phase':'emit','argv':[
        '/opt/n1-rust/bin/cargo','test','--manifest-path','/work/bowfin/Cargo.toml',
        '--package','bowfin-compiler','--test','bed_038_n1_emit','--profile',profile,
        '--target','x86_64-unknown-linux-gnu','--locked','--offline','--target-dir',target,
        '--','--exact','bed_038_n1_emit','--nocapture'], 'environment':env})
    for root in ROOTS:
        commands.append({'phase':'llvm-opt','root':root,'argv':[
            '/usr/bin/opt-18','-passes=default<O0>','-verify-each','-S',
            f'{out}/{root}.generated.ll','-o',f'{out}/{root}.optimized.ll'], 'environment':env})
        commands.append({'phase':'llvm-llc','root':root,'argv':[
            '/usr/bin/llc-18','-O=0','-mtriple=x86_64-pc-linux-gnu','-mcpu=x86-64',
            '-relocation-model=pic','-code-model=small','-filetype=obj',
            f'{out}/{root}.optimized.ll','-o',f'{out}/{root}.llvm.o'], 'environment':env})
    for root in ROOTS:
        commands.append({'phase':'c-gcc','root':root,'argv':[
            '/usr/bin/gcc-14','-B/usr/bin/','-std=gnu17','-O0','-m64','-march=x86-64',
            '-mtune=generic','-fPIC','-fno-common','-fno-strict-aliasing',
            '-fvisibility=hidden','-fstack-protector-strong','-fcf-protection=full',
            '-Wall','-Wextra','-Wconversion','-Werror','-c',
            f'{out}/{root}.generated.c','-o',f'{out}/{root}.c.o'], 'environment':env})
    ordered=[f'{out}/{root}.{route}.o' for route in ('llvm','c') for root in ROOTS]
    link_env={**env,'RUSTFLAGS':COMMON_RUSTFLAGS+' '+ ' '.join('-C link-arg='+x for x in ordered)}
    commands.append({'phase':'link-no-run','argv':[
        '/opt/n1-rust/bin/cargo','test','--manifest-path','/work/bowfin/Cargo.toml',
        '--package','bowfin-compiler','--test','bed_038_n1','--profile',profile,
        '--target','x86_64-unknown-linux-gnu','--locked','--offline','--target-dir',target,
        '--no-run','--message-format=json'], 'environment':link_env,
        'ordered_native_objects':ordered})
    commands.append({'phase':'matrix','argv':['<UNIQUE_CARGO_JSON_TEST_EXECUTABLE>',
                                              '--exact','bed_038_n1_matrix','--nocapture'],
                     'environment':env,
                     'entry_gate':'required authenticated material, native-object, final import and rooted-call inspection'})
    return {'schema':'b38-n1-fc6-command-plan-v1','status':'PLAN_ONLY_INCOMPLETE',
            'profile':profile,'working_directory':'/work/bowfin','uid':0,'gid':0,'umask':'022',
            'pre_profile_empty_mode_0700':['/work/n1/home','/work/n1/cargo-home','/work/n1/tmp',out,target],
            'execution_gate':'UNIMPLEMENTED; native entry and all build execution forbidden',
            'commands':commands}


def main():
    parser=argparse.ArgumentParser()
    parser.add_argument('--profile',required=True,choices=('dev','release'))
    parser.add_argument('--execute',action='store_true')
    args=parser.parse_args()
    print(json.dumps(command(args.profile),sort_keys=True,separators=(',',':')))
    if args.execute:
        print('INCOMPLETE: command execution is disabled until all custody, projection and inspection gates are implemented',file=sys.stderr)
        return 1
    return 0


if __name__=='__main__':
    sys.exit(main())
