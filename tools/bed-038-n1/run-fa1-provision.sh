#!/bin/bash
# Actions-only selected installer under the prepared per-command supervisor.
# The supervisor's admission gate is currently closed before fork; this
# wrapper always returns INCOMPLETE and cannot authorize a native build.
set -euo pipefail
umask 022
[[ $# == 0 ]] || exit 1
source=/work/n1/runtime-root/work/bowfin
evidence=/work/n1/orchestration/evidence
[[ -d $source && ! -L $source && -f "$evidence/fa1-staged-materials.status" &&
   ! -L "$evidence/fa1-staged-materials.status" ]] || exit 1
/usr/bin/python3 -I -B -S "$source/tools/bed-038-n1/bounded-acquisition.py" \
  "$evidence/acquire-fa1-provision" /usr/bin/sudo -n /bin/bash -c '
    set -euo pipefail
    cd /work/n1/runtime-root/work/bowfin
    umask 022
    exec /usr/bin/unshare --net -- /usr/bin/setpriv --bounding-set=-sys_admin --no-new-privs \
      /usr/bin/env -i \
      HOME=/work/n1/home PATH=/opt/n1-rust/bin:/usr/bin:/bin LC_ALL=C LANG=C TZ=UTC SOURCE_DATE_EPOCH=0 \
      CARGO_HOME=/work/n1/cargo-home TMPDIR=/work/n1/tmp CARGO_NET_OFFLINE=true CARGO_INCREMENTAL=0 \
      RUST_BACKTRACE=0 RUSTC=/opt/n1-rust/bin/rustc RUSTDOC=/opt/n1-rust/bin/rustdoc \
      CC=/usr/bin/gcc-14 AR=/usr/bin/x86_64-linux-gnu-ar \
      CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=/usr/bin/gcc-14 \
      "RUSTFLAGS=-C linker=/usr/bin/gcc-14 -C target-cpu=x86-64 -C relocation-model=pic -C code-model=small -C lto=off -C debuginfo=0 -C codegen-units=16 -C link-arg=-B/usr/bin/ -C link-arg=-Wl,--build-id=none -C link-arg=-Wl,-z,relro -C link-arg=-Wl,-z,now -C link-arg=-Wl,-z,nodynamic-undefined-weak" \
      /usr/bin/python3 -I -B -S /work/n1/runtime-root/work/bowfin/tools/bed-038-n1/fa1-provision-supervised.py
  ' --
