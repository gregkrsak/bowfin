#!/bin/bash
# Actions-only setup. Checkout is performed directly in the source tmpfs that
# would later be /work/bowfin inside the selected root. This is not an entry
# gate: OCI construction, runtime mount/capability checks and all other N1
# evidence are still required. No source bind, link or source metadata is used.
set -euo pipefail
umask 022
[[ $# == 3 ]] || { echo 'usage: prepare-fa1-chroot-checkout.sh WORKSPACE CANDIDATE TREE' >&2; exit 1; }
workspace=$1; candidate=$2; tree=$3
[[ $workspace == /* && $candidate =~ ^[0-9a-f]{40}$ && $tree =~ ^[0-9a-f]{40}$ ]] || exit 1
root=/work/n1/runtime-root
source=$root/work/bowfin
meta=/work/n1/orchestration/fa1-candidate.git
evidence=/work/n1/orchestration/evidence
manifest=$evidence/source-manifest.tsv
[[ ! -e $root && ! -L $root && ! -e $meta && ! -L $meta &&
   -d $evidence && ! -L $evidence && $(/usr/bin/readlink -e "$evidence") == "$evidence" ]] || exit 1
read -r tag size sha extra < "$evidence/source-manifest.identity"
[[ $tag == SOURCE_MANIFEST_ONLY && $size =~ ^[0-9]+$ && $sha =~ ^[0-9a-f]{64}$ && -z ${extra:-} && $(/usr/bin/stat -c %s "$manifest") == "$size" ]] || exit 1
/usr/bin/readlink /proc/self/ns/net > "$evidence/fa1-host-network-namespace.txt"
/usr/bin/python3 -B "$workspace/tools/bed-038-n1/verify-source.py" "$workspace" "$candidate" "$tree" > "$evidence/fa1-origin.json"
sudo -n /usr/bin/install -d -o 0 -g 0 -m 0755 "$root"
sudo -n /usr/bin/mount -t tmpfs -o nodev,nosuid,mode=0755 tmpfs "$root"
sudo -n /usr/bin/install -d -o 0 -g 0 -m 0755 "$source"
sudo -n /usr/bin/mount -t tmpfs -o nodev,nosuid,mode=0755 tmpfs "$source"
# Metadata is separate from the worktree from the outset. A bare clone with an
# explicit work-tree and detached checkout writes no .git file into source.
sudo -n /usr/bin/env -i PATH=/usr/bin:/bin LC_ALL=C TZ=UTC GIT_CONFIG_NOSYSTEM=1 \
    GIT_CONFIG_GLOBAL=/dev/null GIT_TERMINAL_PROMPT=0 \
    /usr/bin/git -c "safe.directory=$workspace" -c protocol.file.allow=always \
    clone --bare --no-local --no-hardlinks -- "$workspace" "$meta" \
    > "$evidence/fa1-clone.stdout" 2> "$evidence/fa1-clone.stderr"
sudo -n /usr/bin/env -i PATH=/usr/bin:/bin LC_ALL=C TZ=UTC GIT_CONFIG_NOSYSTEM=1 \
    GIT_CONFIG_GLOBAL=/dev/null GIT_TERMINAL_PROMPT=0 \
    /usr/bin/git --git-dir="$meta" --work-tree="$source" checkout --detach "$candidate" \
    > "$evidence/fa1-checkout.stdout" 2> "$evidence/fa1-checkout.stderr"
# Git metadata is outside the worktree; check both the selected HEAD and the
# exact index tree, then compare every exported path to the candidate manifest.
[[ $(sudo -n /usr/bin/git --git-dir="$meta" rev-parse HEAD) == "$candidate" && \
   $(sudo -n /usr/bin/git --git-dir="$meta" --work-tree="$source" write-tree) == "$tree" ]] || exit 1
/usr/bin/python3 -B "$workspace/tools/bed-038-n1/verify-source-export.py" "$source" "$manifest" "$sha" "$candidate" "$tree" > "$evidence/fa1-before-freeze.json"
/bin/cat /proc/self/mountinfo > "$evidence/fa1-mount-before.txt"
sudo -n /usr/bin/mount -o remount,ro,nodev,nosuid "$source"
/bin/cat /proc/self/mountinfo > "$evidence/fa1-mount-after.txt"
/usr/bin/python3 -B - "$evidence/fa1-mount-before.txt" "$evidence/fa1-mount-after.txt" "$source" "$candidate" "$tree" "$sha" > "$evidence/fa1-checkout-mount.json" <<'PY'
import json,os,sys

def parse(path, target):
 data=open(path,encoding='utf-8').read(4*1024*1024+1)
 if len(data)>4*1024*1024: raise ValueError('mountinfo size')
 matches=[]
 for line in data.splitlines():
  left,sep,right=line.partition(' - '); f=left.split(); r=right.split()
  if not sep or len(f)<6 or len(r)<3: raise ValueError('mountinfo framing')
  point=f[4]
  if point.startswith(target+'/'): raise ValueError('unexpected source submount')
  if point==target: matches.append((f,r))
 if len(matches)!=1: raise ValueError('source mount identity')
 f,r=matches[0]
 if not f[0].isdigit() or not f[1].isdigit() or f[3]!='/' or r[0]!='tmpfs': raise ValueError('source is not its own tmpfs')
 return {'id':f[0], 'parent':f[1], 'device':f[2], 'root':f[3], 'target':f[4],
         'options':f[5].split(','), 'filesystem':r[0], 'mount_source':r[1]}
before=parse(sys.argv[1],sys.argv[3]); after=parse(sys.argv[2],sys.argv[3])
if any(before[k]!=after[k] for k in ('id','parent','device','root','target','filesystem','mount_source')):
 raise ValueError('source mount changed during freeze')
if 'rw' not in before['options'] or 'ro' in before['options'] or not {'ro','nodev','nosuid'} <= set(after['options']) or 'rw' in after['options']:
 raise ValueError('source freeze options')
st=os.stat(sys.argv[3],follow_symlinks=False)
print(json.dumps({'schema':'n1-fa1-checkout-setup-v1','status':'CHECKOUT_SETUP_ONLY',
 'candidate':sys.argv[4], 'candidate_tree':sys.argv[5], 'manifest_sha256':sys.argv[6],
 'mount':after, 'source_dev':st.st_dev, 'source_ino':st.st_ino,
 'continuous_runtime_custody':'NOT_PROVEN'},sort_keys=True,separators=(',',':')))
PY
/usr/bin/python3 -B "$workspace/tools/bed-038-n1/verify-source-export.py" "$source" "$manifest" "$sha" "$candidate" "$tree" > "$evidence/fa1-after-freeze.json"
printf '%s\n' 'CHECKOUT_SETUP_ONLY; selected root, chroot runtime privilege/mount proof and cohort custody remain INCOMPLETE' > "$evidence/fa1-checkout-status.txt"
