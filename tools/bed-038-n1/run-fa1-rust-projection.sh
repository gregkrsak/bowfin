#!/bin/bash
# Actions-only comparison of the selected Rust installer payload with the
# provisioned chroot. It remains INCOMPLETE and never authorizes a build.
set -euo pipefail
umask 022
[[ $# == 0 ]] || exit 1
root=/work/n1/runtime-root
source=$root/work/bowfin
evidence=/work/n1/orchestration/evidence
log=$evidence/command-records/provision.stdout
[[ -f $log && ! -L $log && -d "$root/opt/n1-rust" && ! -L "$root/opt/n1-rust" &&
   -d /work/n1/tmp/materials/rust && ! -L /work/n1/tmp/materials/rust ]] || exit 1
mapfile -t matches < <(/usr/bin/awk '/^N1_RUST_STAGING=/{print substr($0,17)}' "$log")
[[ ${#matches[@]} == 1 && ${matches[0]} =~ ^/work/n1/tmp/rust-components\.[A-Za-z0-9]{8}$ ]] || exit 1
staging=${matches[0]}
[[ ! -e "$evidence/fa1-rust-projection.json" && ! -e "$evidence/fa1-rust-projection.stderr" ]] || exit 1
set +e
sudo -n /usr/bin/setpriv --bounding-set=-sys_admin --no-new-privs /usr/bin/env -i \
  HOME=/work/n1/home PATH=/opt/n1-rust/bin:/usr/bin:/bin LC_ALL=C LANG=C TZ=UTC SOURCE_DATE_EPOCH=0 \
  CARGO_HOME=/work/n1/cargo-home TMPDIR=/work/n1/tmp CARGO_NET_OFFLINE=true CARGO_INCREMENTAL=0 \
  RUST_BACKTRACE=0 RUSTC=/opt/n1-rust/bin/rustc RUSTDOC=/opt/n1-rust/bin/rustdoc \
  CC=/usr/bin/gcc-14 AR=/usr/bin/x86_64-linux-gnu-ar \
  CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=/usr/bin/gcc-14 \
  "RUSTFLAGS=-C linker=/usr/bin/gcc-14 -C target-cpu=x86-64 -C relocation-model=pic -C code-model=small -C lto=off -C debuginfo=0 -C codegen-units=16 -C link-arg=-B/usr/bin/ -C link-arg=-Wl,--build-id=none -C link-arg=-Wl,-z,relro -C link-arg=-Wl,-z,now -C link-arg=-Wl,-z,nodynamic-undefined-weak" \
  /usr/bin/python3 -I -B -S "$source/tools/bed-038-n1/project-rust-inputs.py" \
  /work/n1/tmp/materials/rust "$root/opt/n1-rust" "$staging" \
  > "$evidence/fa1-rust-projection.json" 2> "$evidence/fa1-rust-projection.stderr"
status=$?
set -e
printf '%s\n' "$status" > "$evidence/fa1-rust-projection.status"
printf '%s\n' 'INCOMPLETE: Rust payload observation does not establish root, loader or continuous custody' > "$evidence/fa1-rust-projection.result"
exit 1
