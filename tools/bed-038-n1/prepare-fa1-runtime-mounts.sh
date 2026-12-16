#!/bin/bash
# Actions-only, fixed mount setup after partial OCI-root checking. No source
# bind is used. This prepares later work but does not prove cohort custody.
set -euo pipefail
umask 022
[[ $# == 0 ]] || exit 1
root=/work/n1/runtime-root
source=$root/work/bowfin
evidence=/work/n1/orchestration/evidence/fa1-runtime-mounts
[[ -d $root && ! -L $root && -d $source && ! -L $source && ! -e $evidence ]] || exit 1
[[ $(/usr/bin/readlink -e "$root") == "$root" && $(/usr/bin/readlink -e "$source") == "$source" ]] || exit 1
/usr/bin/mkdir -m 0700 "$evidence"
/bin/cat /proc/self/mountinfo > "$evidence/mount-before.txt"
/usr/bin/python3 -B - "$source/tools/bed-038-n1/fa1-oci-helpers.py" /work/n1/orchestration/evidence/fa1-checkout-mount.json <<'PY'
import importlib.util,json,sys
spec=importlib.util.spec_from_file_location('n1_fa1_mount_precheck',sys.argv[1])
module=importlib.util.module_from_spec(spec); spec.loader.exec_module(module)
module.source_mount(json.load(open(sys.argv[2],encoding='utf-8')))
PY
# Each mountpoint is a real directory inside the authenticated root. Source is
# not a mount target here, and its earlier read-only mount must remain intact.
for path in work/n1 work/target dev proc; do
    [[ ! -L "$root/$path" ]] || exit 1
    if [[ ! -e "$root/$path" ]]; then sudo -n /usr/bin/install -d -o 0 -g 0 -m 0755 "$root/$path"; fi
    [[ -d "$root/$path" && $(/usr/bin/readlink -e "$root/$path") == "$root/$path" ]] || exit 1
done
sudo -n /usr/bin/mount -t tmpfs -o nodev,nosuid,mode=0755 tmpfs "$root/work/n1"
sudo -n /usr/bin/mount -t tmpfs -o nodev,nosuid,mode=0755 tmpfs "$root/work/target"
# An isolated tmpfs provides the ordinary Linux device interfaces; no host
# device or source bind is introduced. These are runtime interfaces, not OCI
# archive or N1 toolchain material.
sudo -n /usr/bin/mount -t tmpfs -o nosuid,mode=0755 tmpfs "$root/dev"
for spec in 'null 1 3' 'zero 1 5' 'random 1 8' 'urandom 1 9'; do
    read -r name major minor <<< "$spec"
    sudo -n /usr/bin/mknod -m 0666 "$root/dev/$name" c "$major" "$minor"
done
sudo -n /usr/bin/install -d -o 0 -g 0 -m 1777 "$root/dev/shm"
sudo -n /usr/bin/mount -t tmpfs -o nosuid,nodev,mode=1777 tmpfs "$root/dev/shm"
sudo -n /usr/bin/mount -t proc -o nosuid,nodev,noexec proc "$root/proc"
/bin/cat /proc/self/mountinfo > "$evidence/mount-after.txt"
/usr/bin/python3 -B - "$evidence/mount-before.txt" "$evidence/mount-after.txt" /work/n1/orchestration/evidence/fa1-checkout-mount.json "$source" <<'PY'
import json,sys
setup=json.load(open(sys.argv[3],encoding='utf-8'))
if setup.get('status')!='CHECKOUT_SETUP_ONLY': raise SystemExit('missing checkout identity')
expected=setup.get('mount',{})
def find(path):
 text=open(path,encoding='utf-8').read(4*1024*1024+1)
 if len(text)>4*1024*1024: raise ValueError('mountinfo size')
 rows=[]
 for line in text.splitlines():
  a,sep,b=line.partition(' - '); f=a.split(); r=b.split()
  if not sep or len(f)<6 or len(r)<3: raise ValueError('mountinfo framing')
  if f[4].startswith(sys.argv[4]+'/'): raise ValueError('source submount')
  if f[4]==sys.argv[4]: rows.append((f,r))
 if len(rows)!=1: raise ValueError('source mount count')
 f,r=rows[0]
 if (f[0]!=expected.get('id') or f[2]!=expected.get('device') or f[3]!=expected.get('root') or
     r[0]!=expected.get('filesystem') or r[1]!=expected.get('mount_source') or
     not {'ro','nodev','nosuid'} <= set(f[5].split(',')) or 'rw' in f[5].split(',')):
  raise ValueError('source mount identity or mode changed')
 return (f[0],f[2],f[3],r[0],r[1])
if find(sys.argv[1])!=find(sys.argv[2]): raise SystemExit('source mount changed')
PY
printf '%s\n' 'RUNTIME_MOUNTS_CONFIGURED_ONLY; exact device/mount identity, network isolation, process association and continuous custody remain INCOMPLETE' > "$evidence/status.txt"
