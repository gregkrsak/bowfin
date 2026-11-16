#!/bin/bash
# Future Actions-only, bounded stop/observation of the selected base shell
# supervisor. It cannot qualify provisioning, source custody, or native entry.
set -euo pipefail
umask 022
[[ $# == 3 ]] || { echo 'usage: settle-supervisor.sh CONTAINER IMAGE OUTPUT_DIR' >&2; exit 1; }
container=$1; image=$2; base=$3
supervisor="umask 022; trap 'exit 0' TERM INT; while :; do /bin/sleep 1; done"
[[ "$container" =~ ^[0-9a-f]{64}$ && "$image" =~ ^sha256:[0-9a-f]{64}$ && "$base" = /* && ! -e "$base" ]] || exit 1
[[ -x /work/bowfin/tools/bed-038-n1/docker-local.sh && -x /usr/bin/python3 && -x /usr/bin/timeout ]] || exit 1
mkdir -m 0700 "$base"
/usr/bin/date -u +'%Y-%m-%dT%H:%M:%S.%NZ' > "$base/start-utc.txt"
/work/bowfin/tools/bed-038-n1/docker-local.sh inspect "$container" > "$base/before.json"
/usr/bin/python3 -B - "$base/before.json" "$container" "$image" "$supervisor" <<'PY'
import json,sys
x=json.load(open(sys.argv[1],encoding='utf-8'))
if len(x)!=1: raise SystemExit('container count')
c=x[0]; h=c.get('HostConfig',{}); s=c.get('State',{})
if (c.get('Id')!=sys.argv[2] or c.get('Image')!=sys.argv[3] or not s.get('Running')
 or not h.get('ReadonlyRootfs') or h.get('NetworkMode')!='none'
 or c.get('Config',{}).get('Cmd')!=['/bin/sh','-c',sys.argv[4]]):
 raise SystemExit('supervisor identity/configuration')
PY
printf '%s\0' /work/bowfin/tools/bed-038-n1/docker-local.sh stop --time 5 "$container" > "$base/argv.nul"
set +e
/usr/bin/timeout 15s /work/bowfin/tools/bed-038-n1/docker-local.sh stop --time 5 "$container" > "$base/stop.stdout" 2> "$base/stop.stderr"
stop_status=$?
set -e
printf '%s\n' "$stop_status" > "$base/stop.status"
/work/bowfin/tools/bed-038-n1/docker-local.sh inspect "$container" > "$base/after.json"
/usr/bin/date -u +'%Y-%m-%dT%H:%M:%S.%NZ' > "$base/end-utc.txt"
/usr/bin/python3 -B - "$base/before.json" "$base/after.json" "$container" "$image" "$stop_status" <<'PY'
import json,sys
before=json.load(open(sys.argv[1],encoding='utf-8'))[0]
after=json.load(open(sys.argv[2],encoding='utf-8'))[0]
s=after.get('State',{}); b=before.get('State',{})
if (sys.argv[5]!='0' or after.get('Id')!=sys.argv[3] or after.get('Image')!=sys.argv[4]
 or s.get('Running') or s.get('Status')!='exited' or s.get('ExitCode')!=0
 or s.get('OOMKilled') or s.get('Error') or s.get('StartedAt')!=b.get('StartedAt')
 or not s.get('FinishedAt') or s['FinishedAt'].startswith('0001-')):
 raise SystemExit('bounded supervisor stop/settlement incomplete')
PY
printf '%s\n' 'SUPERVISOR_EXIT_ONLY; output custody, component execution and phase gates remain INCOMPLETE.' > "$base/status.txt"
cat "$base/status.txt" >&2
exit 1
