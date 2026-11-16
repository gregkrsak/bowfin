#!/usr/bin/env python3
"""Future Actions-only fixed transport for selected in-container binutils.

Inputs and tool bytes are copied and hashed before/after each invocation. The
container must use a read-only root, no source mount, no networking, and only
read-only toolchain/output mounts. Candidate/source and runtime custody require
independent proof. Output is transport evidence only; no call authorizes native
entry and status is always INCOMPLETE. Do not run locally as acceptance evidence.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import selectors
import stat
import subprocess
import sys
import tempfile
import time

DOCKER = '/work/bowfin/tools/bed-038-n1/docker-local.sh'
ROOTS = ('compute', 'trap', 'short', 'wide_trap')
TOOLS = {'readelf': '/usr/bin/x86_64-linux-gnu-readelf',
         'objdump': '/usr/bin/x86_64-linux-gnu-objdump'}
OBJECT_INSPECTIONS = {'header': ('readelf', ('-hW',)),
                      'sections': ('readelf', ('-SW',)),
                      'symbols': ('readelf', ('-sW',)),
                      'relocations': ('readelf', ('-rW',)),
                      'disassembly': ('objdump', ('-drw',))}
FINAL_INSPECTIONS = {'header': ('readelf', ('-hW',)),
                     'segments': ('readelf', ('-lW',)),
                     'dynamic': ('readelf', ('-dW',)),
                     'dynsym': ('readelf', ('--dyn-syms', '-W')),
                     'relocations': ('readelf', ('-rW',)),
                     'disassembly': ('objdump', ('-drw',))}
CRT = {name: '/usr/lib/x86_64-linux-gnu/' + name for name in ('Scrt1.o', 'crti.o', 'crtn.o')}
CRT.update({name: '/usr/lib/gcc/x86_64-linux-gnu/14/' + name for name in ('crtbeginS.o', 'crtendS.o')})
PROVIDERS = {'libc': '/usr/lib/x86_64-linux-gnu/libc.so.6',
             'libgcc': '/usr/lib/x86_64-linux-gnu/libgcc_s.so.1',
             'loader': '/usr/lib/x86_64-linux-gnu/ld-linux-x86-64.so.2'}
LIMIT = 16 * 1024 * 1024


def sha_file(path):
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
    try:
        before = os.fstat(fd)
        if not stat.S_ISREG(before.st_mode) or before.st_size > 512 * 1024 * 1024:
            raise ValueError('copied item is not bounded regular file')
        digest = hashlib.sha256()
        while True:
            b = os.read(fd, 1024 * 1024)
            if not b:
                break
            digest.update(b)
        after = os.fstat(fd)
        if (before.st_dev,before.st_ino,before.st_size,before.st_mtime_ns,before.st_ctime_ns) != (after.st_dev,after.st_ino,after.st_size,after.st_mtime_ns,after.st_ctime_ns):
            raise ValueError('copied item changed while hashing')
        return {'size': before.st_size, 'sha256': digest.hexdigest(), 'mode': stat.S_IMODE(before.st_mode)}
    finally:
        os.close(fd)


def invoke(argv, stdout_path, stderr_path):
    start = time.time_ns()
    with open(stdout_path, 'xb') as out, open(stderr_path, 'xb') as err:
        process = subprocess.Popen(argv, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                   env={'PATH':'/usr/bin:/bin','LC_ALL':'C','LANG':'C','TZ':'UTC'})
        selector = selectors.DefaultSelector()
        selector.register(process.stdout, selectors.EVENT_READ, out)
        selector.register(process.stderr, selectors.EVENT_READ, err)
        counts = {out: 0, err: 0}
        deadline = time.monotonic() + 120
        try:
            while selector.get_map():
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    raise ValueError('inspection transport timed out; container settlement unproved')
                for key, _ in selector.select(min(remaining, 0.2)):
                    data = os.read(key.fileobj.fileno(), 65536)
                    if not data:
                        selector.unregister(key.fileobj)
                        continue
                    output = key.data
                    room = LIMIT - counts[output]
                    output.write(data[:room])
                    counts[output] += min(len(data), room)
                    if len(data) > room:
                        raise ValueError('inspection output limit; container settlement unproved')
            code = process.wait(timeout=max(0.01, deadline-time.monotonic()))
        except BaseException:
            if process.poll() is None:
                process.kill()
                process.wait()
            raise
        finally:
            selector.close()
    out_size = os.stat(stdout_path).st_size
    err_size = os.stat(stderr_path).st_size
    if out_size > LIMIT or err_size > LIMIT or code != 0 or err_size != 0:
        raise ValueError('inspection transport failed or exceeded output bound')
    return {'argv': argv, 'started_unix_ns': start, 'finished_unix_ns': time.time_ns(),
            'exit_status': code, 'stdout': sha_file(stdout_path), 'stderr': sha_file(stderr_path)}


def docker_inspect(container):
    p = subprocess.run([DOCKER, 'inspect', container], stdin=subprocess.DEVNULL,
                       stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=30,
                       env={'PATH':'/usr/bin:/bin','LC_ALL':'C','LANG':'C','TZ':'UTC'}, check=False)
    if p.returncode or len(p.stdout)>4*1024*1024 or len(p.stderr)>1024*1024:
        raise ValueError('docker inspection failed')
    value=json.loads(p.stdout)
    if not isinstance(value,list) or len(value)!=1:
        raise ValueError('docker inspection count')
    return value[0],p.stdout,p.stderr


def identity(value, container, image):
    state=value.get('State',{}); host=value.get('HostConfig',{}); mounts=value.get('Mounts') or []
    if (value.get('Id') != container or value.get('Image') != image or not state.get('Running')
        or state.get('Pid',0)<=0 or not host.get('ReadonlyRootfs') or host.get('NetworkMode')!='none'
        or 'ALL' not in (host.get('CapDrop') or [])):
        raise ValueError('container identity or configuration')
    expected={'/usr','/etc','/var','/opt','/work/n1','/work/target'}
    if len(mounts)!=len(expected) or {m.get('Destination') for m in mounts}!=expected:
        raise ValueError('container mount inventory')
    if any(m.get('Type')!='volume' or m.get('RW') for m in mounts):
        raise ValueError('inspection requires all projected input mounts read-only')
    return {'pid':state['Pid'], 'started_at':state.get('StartedAt'), 'image':image,
            'mounts':sorted((m.get('Name'),m.get('Source'),m.get('Destination')) for m in mounts)}


def copy_from(container, source, destination):
    p=subprocess.run([DOCKER,'cp',container+':'+source,str(destination)], stdin=subprocess.DEVNULL,
                     stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=120,
                     env={'PATH':'/usr/bin:/bin','LC_ALL':'C','LANG':'C','TZ':'UTC'},check=False)
    if p.returncode or len(p.stdout)>1024*1024 or len(p.stderr)>1024*1024:
        raise ValueError('docker copy failed')
    return sha_file(destination)


def main():
    p=argparse.ArgumentParser()
    p.add_argument('--container',required=True); p.add_argument('--image',required=True)
    p.add_argument('--candidate',required=True); p.add_argument('--tree',required=True)
    p.add_argument('--profile',required=True,choices=('dev','release'))
    p.add_argument('--kind',required=True,choices=('object','crt','provider','final'))
    p.add_argument('--root',choices=ROOTS)
    p.add_argument('--route',choices=('llvm','c'))
    p.add_argument('--crt',choices=tuple(CRT))
    p.add_argument('--provider',choices=tuple(PROVIDERS))
    p.add_argument('--final-path')
    p.add_argument('--inspection',required=True)
    p.add_argument('--input-sha256',required=True); p.add_argument('--tool-sha256',required=True)
    p.add_argument('--evidence',required=True,type=Path)
    a=p.parse_args()
    if not re.fullmatch(r'[0-9a-f]{64}',a.container) or not re.fullmatch(r'sha256:[0-9a-f]{64}',a.image):
        raise ValueError('container or image identity')
    if not all(re.fullmatch(r'[0-9a-f]{40}',x) for x in (a.candidate,a.tree)):
        raise ValueError('candidate/tree identity')
    if not all(re.fullmatch(r'[0-9a-f]{64}',x) for x in (a.input_sha256,a.tool_sha256)):
        raise ValueError('expected SHA-256 identity')
    if not a.evidence.is_absolute():
        raise ValueError('evidence path must be absolute')
    a.evidence.mkdir(mode=0o700,parents=False,exist_ok=False)
    if a.kind == 'object' and a.root and a.route and not (a.crt or a.provider or a.final_path):
        path=f'/work/n1/{a.profile}/{a.root}.{a.route}.o'
        operations=OBJECT_INSPECTIONS
    elif a.kind == 'crt' and a.crt and not (a.root or a.route or a.provider or a.final_path):
        path=CRT[a.crt]
        operations={'symbols': ('readelf', ('-sW',)), 'relocations': ('readelf', ('-rW',))}
    elif a.kind == 'provider' and a.provider and not (a.root or a.route or a.crt or a.final_path):
        path=PROVIDERS[a.provider]
        operations={'dynsym': ('readelf', ('--dyn-syms', '-W'))}
    elif a.kind == 'final' and a.final_path and not (a.root or a.route or a.crt or a.provider):
        cargo_profile='debug' if a.profile=='dev' else 'release'
        pattern=rf'/work/target/{a.profile}/x86_64-unknown-linux-gnu/{cargo_profile}/deps/bed_038_n1-[0-9a-f]{{16,64}}'
        if not re.fullmatch(pattern,a.final_path):
            raise ValueError('final executable path outside the exact Cargo target')
        path=a.final_path
        operations=FINAL_INSPECTIONS
    else:
        raise ValueError('invalid target/argument combination')
    if a.inspection not in operations:
        raise ValueError('inspection not allowed for target kind')
    tool_key, flags=operations[a.inspection]
    tool=TOOLS[tool_key]
    before,before_bytes,before_err=docker_inspect(a.container)
    before_identity=identity(before,a.container,a.image)
    (a.evidence/'inspect-before.json').write_bytes(before_bytes)
    (a.evidence/'inspect-before.stderr').write_bytes(before_err)
    input_before=copy_from(a.container,path,a.evidence/'input-before')
    tool_before=copy_from(a.container,tool,a.evidence/'tool-before')
    if input_before['sha256']!=a.input_sha256 or tool_before['sha256']!=a.tool_sha256:
        raise ValueError('projected object or tool digest mismatch')
    argv=[DOCKER,'exec','--workdir=/work/bowfin',a.container,'/usr/bin/env','-i',
          'LC_ALL=C','LANG=C','TZ=UTC',tool,*flags,path]
    command=invoke(argv,a.evidence/'stdout.bin',a.evidence/'stderr.bin')
    input_after=copy_from(a.container,path,a.evidence/'input-after')
    tool_after=copy_from(a.container,tool,a.evidence/'tool-after')
    after,after_bytes,after_err=docker_inspect(a.container)
    (a.evidence/'inspect-after.json').write_bytes(after_bytes)
    (a.evidence/'inspect-after.stderr').write_bytes(after_err)
    if identity(after,a.container,a.image)!=before_identity or input_after!=input_before or tool_after!=tool_before:
        raise ValueError('container, input or tool identity drift')
    result={'schema':'n1-inspection-transport-v1','status':'INCOMPLETE',
            'reason':'source/candidate association, projected tool authority, inspection parsers and final rooted-call policy remain unproved',
            'candidate':a.candidate,'tree':a.tree,'container':a.container,'image':a.image,
            'configuration':{'profile':a.profile,'kind':a.kind,'root':a.root,'route':a.route,
                             'crt':a.crt,'provider':a.provider,'inspection':a.inspection},
            'input_path':path,'input':input_before,'tool_path':tool,'tool':tool_before,
            'container_identity':before_identity,'command':command}
    (a.evidence/'transport.json').write_text(json.dumps(result,sort_keys=True,separators=(',',':'))+'\n',encoding='utf-8')
    print('INCOMPLETE: fixed transport completed but cannot authorize native entry',file=sys.stderr)
    return 1


if __name__=='__main__':
    try:
        sys.exit(main())
    except Exception as exc:
        print('inspection transport failed:',type(exc).__name__,str(exc),file=sys.stderr)
        sys.exit(1)
