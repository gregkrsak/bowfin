#!/usr/bin/env bash
set -euo pipefail

if (( $# != 6 )); then
    printf '%s\n' 'Usage: bash verify-wave-three-package.sh ARCHIVE NEW_RECOVERY_DIR EXPECTED_BYTES EXPECTED_SHA256 EXPECTED_COMMIT EXPECTED_TREE' >&2
    exit 2
fi

archive=$(realpath -e -- "$1")
destination_parent=$(realpath -e -- "$(dirname -- "$2")")
destination_name=$(basename -- "$2")
destination="$destination_parent/$destination_name"
expected_bytes=$3
expected_sha256=$4
expected_commit=$5
expected_tree=$6
[[ -f "$archive" && -d "$destination_parent" ]]
[[ "$destination_name" != / && "$destination_name" != . && "$destination_name" != .. ]]
[[ ! -e "$destination" && ! -L "$destination" ]]
[[ "$expected_bytes" =~ ^[0-9]+$ && "$expected_sha256" =~ ^[a-f0-9]{64}$ ]]
[[ "$expected_commit" =~ ^[a-f0-9]{40}$ && "$expected_tree" =~ ^[a-f0-9]{40}$ ]]
test "$(stat -c %s -- "$archive")" = "$expected_bytes"
test "$(sha256sum < "$archive" | cut -d ' ' -f 1)" = "$expected_sha256"
printf 'ARCHIVE_BYTES_AND_SHA256 PASS %s bytes %s\n' "$expected_bytes" "$expected_sha256"

python3 -I -B - "$archive" "$destination" <<'PY'
import pathlib
import subprocess
import sys
import tempfile
import zipfile

archive, destination = map(pathlib.Path, sys.argv[1:])
with tempfile.TemporaryDirectory(prefix="wave-three-verifier.", dir=destination.parent) as directory:
    verifier = pathlib.Path(directory) / "continuation-package.py"
    with zipfile.ZipFile(archive) as package:
        verifier.write_bytes(package.read("tools/continuation-package.py"))
    subprocess.run(
        [sys.executable, "-I", "-B", str(verifier), "verify", str(archive),
         "--extract-to", str(destination)],
        check=True,
    )
PY

unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_COMMON_DIR
export GIT_OPTIONAL_LOCKS=0 GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null LC_ALL=C
baseline=56d8d9f8c452d70cb7441eb1290461d6b924f5e7
restored="$destination/restored"
git_repo() { git -C "$restored" "$@"; }
test "$(git_repo branch --show-current)" = bed-038-n1-implementation
test "$(git_repo rev-parse HEAD)" = "$expected_commit"
test "$(git_repo rev-parse 'HEAD^{tree}')" = "$expected_tree"
test "$(git_repo show -s --format=%P HEAD)" = "$baseline"
test "$(git_repo rev-parse "$baseline^{tree}")" = a7582c7629e5a2ac29a05ea42007d4197282e29d
test "$(git_repo show -s --format=%P "$baseline")" = 2c8a9b19a8e4cef7f60d1a6754c36b3bb16eceb8
test "$(git_repo show -s --format='%an <%ae>' HEAD)" = 'Arnold (Bowfin) <1382511+gregkrsak@users.noreply.github.com>'
test "$(git_repo show -s --format='%cn <%ce>' HEAD)" = 'Arnold (Bowfin) <1382511+gregkrsak@users.noreply.github.com>'
expected_body=$'test: verify trap T2 Wave 3 hardening and positive custody\n\nAuthored by Arnold (Antigravity / Gemini 4 Carbon High) at Greg Krsak\'s direction.'
test "$(git_repo show -s --format=%B HEAD)" = "$expected_body"
test "$(git_repo ls-files -z | tr -cd '\0' | wc -c)" -eq 571
git_repo diff --name-status --no-renames "$baseline" HEAD -- \
    | cmp - "$destination/receipts/approved-changed-paths.tsv"
git_repo cat-file commit HEAD | cmp - "$destination/receipts/checkpoint.commit"
git_repo diff --check "$baseline" HEAD --

rev_idx="$destination/reverse-check.index"
GIT_INDEX_FILE="$rev_idx" git_repo read-tree HEAD
GIT_INDEX_FILE="$rev_idx" git_repo apply --cached -R "$destination/continuation.patch"
test "$(GIT_INDEX_FILE="$rev_idx" git_repo write-tree)" = a7582c7629e5a2ac29a05ea42007d4197282e29d
rm -f -- "$rev_idx"
printf 'DELTA_REVERSAL PASS %s -> a7582c7629e5a2ac29a05ea42007d4197282e29d\n' "$expected_tree"

check_raw_index() {
    local label=$1 inventory=$2
    GIT_INDEX_FILE="$destination/receipts/$label.raw.index" git_repo ls-files --stage -z \
        | cmp - "$destination/$inventory"
    printf 'RAW_INDEX_READBACK PASS %s\n' "$label"
}

check_raw_index baseline pre-edit.inventory.stage.z
check_raw_index final final.inventory.stage.z

for patch in continuation.patch full-from-preserved-checkout-head.patch full-from-frozen-head.patch; do
    printf 'PATCH_RECEIPT_SHA256 %s %s\n' "$patch" \
        "$(sha256sum < "$destination/$patch" | cut -d ' ' -f 1)"
done

(
    cd -- "$destination/receipts/retained-objects"
    test "$(stat -c %s -- rust-trap-object.bin)" = 28920
    test "$(stat -c %s -- rust-compute-object.bin)" = 61219
    sha256sum -c <<'OBJECTS'
b36d92fca336ea476b1326454667285d9d8ac08a6ed30582da0372fd531584aa  rust-trap-object.bin
b604ab3bc5d92f311e187954bed401291058399b691a6cf928c93411913b33a6  rust-compute-object.bin
OBJECTS
)

executable=$(cat "$destination/receipts/library-test-executable.path")
name=$(basename -- "$executable")
python3 -I -B - "$archive" "receipts/executable/$name" <<'PY'
import sys
import zipfile

with zipfile.ZipFile(sys.argv[1]) as package:
    info = package.getinfo(sys.argv[2])
mode = (info.external_attr >> 16) & 0o777
if mode != 0o755:
    raise SystemExit(f"executable member mode {oct(mode)} is not 0o755")
print(f"EXECUTABLE_MEMBER PASS mode {oct(mode)} bytes {info.file_size}")
PY
test "$(stat -c %s -- "$destination/receipts/executable/$name")" = 348029592
(
    cd -- "$destination/receipts/executable"
    sha256sum -c SHA256SUMS
)
printf 'EXECUTABLE_IDENTITY PASS mode 755 bytes 348029592\n'

test -z "$(git_repo status --porcelain=v1 --untracked-files=all)"
printf 'INDEPENDENT_RECOVERY PASS %s\n' "$restored"
