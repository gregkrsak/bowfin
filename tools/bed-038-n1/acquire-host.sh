#!/bin/bash
# Run only fixed-material host transports under the FC6 uid/cwd/env contract.
# This is not toolchain projection, source-custody acceptance, or native entry.
# It has not been executed; setup/capability availability remains an Actions gate.
set -euo pipefail
umask 022
evidence=/work/n1/orchestration/evidence
source=/work/n1/runtime-root/work/bowfin
[[ -d "$evidence" && ! -L "$evidence" && -d "$source" && ! -L "$source" &&
   -x /usr/bin/setpriv && -x /usr/bin/python3 && ! -e /work/n1/tmp && ! -L /work/n1/tmp &&
   ! -e /work/n1/home && ! -L /work/n1/home ]] || exit 1
sudo -n /usr/bin/install -d -o 0 -g 0 -m 0700 /work/n1/tmp
sudo -n /usr/bin/install -d -o 0 -g 0 -m 0700 /work/n1/home
python_real=$(/usr/bin/readlink -e /usr/bin/python3)
[[ $python_real == /* && -f $python_real && ! -L $python_real ]] || exit 1
/usr/bin/stat -c 'path=%n size=%s mode=%a uid=%u gid=%g' -- "$python_real" > "$evidence/host-python.identity"
/usr/bin/sha256sum -- "$python_real" >> "$evidence/host-python.identity"
printf 'client=/usr/bin/python3 resolved=%s; host transport only, not selected N1 compiler\n' "$python_real" >> "$evidence/host-python.identity"
run_selected() {
    component=$1
    shift
    set +e
    /usr/bin/python3 -I -B -S "$source/tools/bed-038-n1/bounded-acquisition.py" \
      "$evidence/acquire-$component" /usr/bin/sudo -n /bin/bash -c '
        set -euo pipefail
        cd /work/n1/runtime-root/work/bowfin
        umask 022
        exec /usr/bin/setpriv --bounding-set=-sys_admin --no-new-privs /usr/bin/env -i \
          HOME=/work/n1/home PATH=/opt/n1-rust/bin:/usr/bin:/bin LC_ALL=C LANG=C TZ=UTC SOURCE_DATE_EPOCH=0 \
          CARGO_HOME=/work/n1/cargo-home TMPDIR=/work/n1/tmp CARGO_NET_OFFLINE=true CARGO_INCREMENTAL=0 \
          RUST_BACKTRACE=0 RUSTC=/opt/n1-rust/bin/rustc RUSTDOC=/opt/n1-rust/bin/rustdoc \
          CC=/usr/bin/gcc-14 AR=/usr/bin/x86_64-linux-gnu-ar \
          CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=/usr/bin/gcc-14 \
          "RUSTFLAGS=-C linker=/usr/bin/gcc-14 -C target-cpu=x86-64 -C relocation-model=pic -C code-model=small -C lto=off -C debuginfo=0 -C codegen-units=16 -C link-arg=-B/usr/bin/ -C link-arg=-Wl,--build-id=none -C link-arg=-Wl,-z,relro -C link-arg=-Wl,-z,now -C link-arg=-Wl,-z,nodynamic-undefined-weak" \
          "$@"
      ' -- "$@"
    status=$?
    set -e
    printf '%s\n' "$status" > "$evidence/acquire-$component.status"
    [[ $status == 0 ]] || { echo "selected $component transport failed" >&2; exit 1; }
}
for component in oci materials; do
    script=$source/tools/bed-038-n1/acquire-$component.py
    [[ -f "$script" && ! -L "$script" ]] || exit 1
    run_selected "$component" /usr/bin/python3 -I -B -S "$script"
done
run_selected manifest /bin/bash "$source/tools/bed-038-n1/reconstruct-material-manifest.sh"
[[ $(/usr/bin/stat -c %s "$evidence/acquire-manifest.stdout") -le 256 ]] || exit 1
manifest=$(/bin/cat "$evidence/acquire-manifest.stdout")
[[ $manifest =~ ^/work/n1/tmp/n1-material-record\.[A-Za-z0-9]{8}/N1-TL1-MATERIAL-V1\.md$ ]] || exit 1
run_selected verify /usr/bin/python3 -I -B -S "$source/tools/bed-038-n1/verify-materials.py" \
    "$manifest" /work/n1/tmp/materials/ubuntu /work/n1/tmp/materials/rust
# Keep the root-owned acquisition originals untouched. The local Docker client
# runs as the Actions runner, so provide a separately authenticated transport
# copy in the declared orchestration output root. This does not make that copy
# immutable or elevate its projection to an execution authority.
selected=/work/n1/orchestration/selected-inputs
[[ ! -e $selected && ! -L $selected ]] || exit 1
/usr/bin/mkdir -m 0700 "$selected"
sudo -n /usr/bin/cp -a -- /work/n1/tmp/materials/ubuntu "$selected/ubuntu"
sudo -n /usr/bin/cp -a -- /work/n1/tmp/materials/rust "$selected/rust"
sudo -n /usr/bin/cp -a -- /work/n1/tmp/oci-parent/layer.tar.gz "$selected/layer.tar.gz"
sudo -n /usr/bin/cp -a -- /work/n1/tmp/oci-parent/verified.json "$selected/oci-verified.json"
sudo -n /usr/bin/cp -a -- "$manifest" "$selected/N1-TL1-MATERIAL-V1.md"
sudo -n /usr/bin/chown -R "$(/usr/bin/id -u):$(/usr/bin/id -g)" "$selected"
original_oci_sha=$(sudo -n /usr/bin/sha256sum /work/n1/tmp/oci-parent/verified.json | /usr/bin/cut -d ' ' -f 1)
[[ $original_oci_sha =~ ^[0-9a-f]{64}$ && $(/usr/bin/sha256sum "$selected/oci-verified.json" | /usr/bin/cut -d ' ' -f 1) == "$original_oci_sha" ]] || exit 1
printf '%s\n' "$original_oci_sha" > "$evidence/selected-input-copy-oci-record.sha256"
/usr/bin/python3 -I -B -S "$source/tools/bed-038-n1/verify-materials.py" \
    "$selected/N1-TL1-MATERIAL-V1.md" "$selected/ubuntu" "$selected/rust" > "$evidence/selected-input-copy.json"
[[ $(/usr/bin/stat -c %s "$selected/layer.tar.gz") == 29767612 ]] || exit 1
printf '%s  %s\n' 7a48b8f0e5c73d0cc2a85b008978396aa19d253dc1b96fdb0b769ee6dcbeca4a "$selected/layer.tar.gz" | /usr/bin/sha256sum --check --status
printf 'layer_size=29767612\nlayer_sha256=7a48b8f0e5c73d0cc2a85b008978396aa19d253dc1b96fdb0b769ee6dcbeca4a\n' > "$evidence/selected-input-copy-layer.txt"
run_selected guard-before /usr/bin/python3 -I -B -S "$source/tools/bed-038-n1/fa1-host-acquisition-guard.py"
[[ -z $(sudo -n /usr/bin/find /work/n1/home -mindepth 1 -print -quit) ]] || exit 1
run_selected guard-after /usr/bin/python3 -I -B -S "$source/tools/bed-038-n1/fa1-host-acquisition-guard.py"
/usr/bin/sha256sum -- "$python_real" > "$evidence/host-python-after.sha256"
[[ $(/usr/bin/awk '{print $1}' "$evidence/host-python-after.sha256") == \
   $(/usr/bin/awk 'NR==2 {print $1}' "$evidence/host-python.identity") ]] || exit 1
printf '%s\n' 'SELECTED_BYTES_ONLY; projected closure and continuous source custody remain unproved' > "$evidence/host-acquisition-status.txt"
