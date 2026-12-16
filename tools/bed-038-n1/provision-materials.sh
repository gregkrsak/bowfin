#!/bin/bash
# N1-TL1 archive application only; NOT the independent projection gate.
# Inputs have already been obtained without package resolution and must reside
# under /work/n1/tmp/materials/{ubuntu,rust}. All selected hashes are fixed.
set -euo pipefail
umask 022
[[ $(id -u) == 0 && $(id -g) == 0 && $PWD == /work/bowfin ]] || { echo 'N1 provisioning identity mismatch' >&2; exit 1; }
base=/work/bowfin/tools/bed-038-n1
materials=/work/n1/tmp/materials
ubuntu=$materials/ubuntu
rust=$materials/rust
archive_tsv=$base/N1-TL1-archives.tsv
manifest=$(/bin/bash "$base/reconstruct-material-manifest.sh")
[[ $manifest == /work/n1/tmp/n1-material-record.*/N1-TL1-MATERIAL-V1.md && -f "$manifest" && ! -L "$manifest" && -f "$archive_tsv" && ! -L "$archive_tsv" ]] || exit 1
printf '%s  %s\n' 4a731aca7e4fedf44c15ab8c650eb721c48471c0812bf5ce3aa578e24b182368 "$manifest" | /usr/bin/sha256sum --check --status
printf '%s  %s\n' 248b3e90ebad224ce0d0110aec3d7c3db43624152bb533546ae64f4dac9cd217 "$archive_tsv" | /usr/bin/sha256sum --check --status
printf '%s  %s\n' 2a15ffae5c7538bd7cbf0d30fd45ba6304719b8bce916c8a1d7ab7899e4f2c7f /var/lib/dpkg/status | /usr/bin/sha256sum --check --status
[[ -x /usr/bin/dpkg-deb && -x /bin/tar && -x /usr/bin/xz ]] || { echo 'N1 required base extraction tool unavailable' >&2; exit 1; }
[[ -d "$ubuntu" && ! -L "$ubuntu" && -d "$rust" && ! -L "$rust" ]] || exit 1
count=0
bytes=0
while IFS=$'\t' read -r package version architecture size digest archive; do
    if [[ $package == package ]]; then continue; fi
    [[ $architecture == amd64 && $size =~ ^[0-9]+$ && $digest =~ ^[0-9a-f]{64}$ && $archive != */* && $archive != . && $archive != .. ]] || exit 1
    path=$ubuntu/$archive
    [[ -f "$path" && ! -L "$path" && $(/usr/bin/stat -c %s -- "$path") == "$size" ]] || exit 1
    printf '%s  %s\n' "$digest" "$path" | /usr/bin/sha256sum --check --status
    ((count+=1)); ((bytes+=size))
done < "$archive_tsv"
[[ $count == 55 && $bytes == 127280630 ]] || exit 1
for row in \
    'e9e37f18ace35528c48463bd16158e6e4445684d497febaa3127509dbf25701e channel-rust-1.80.0.toml' \
    'ef1692e3d67236868d32ef26f96f47792b1c3a3f9747bbe05c63742464307c4f rustc-1.80.0-x86_64-unknown-linux-gnu.tar.xz' \
    'c722cba93c9627e04a6a5ecc749cde9dda39f15e4d02fb6ae8d0b27e02e6488a rust-std-1.80.0-x86_64-unknown-linux-gnu.tar.xz' \
    '5602ba863f5276cfaa7ed3a8dd94d187fbd0319a1b4bbb9284e77fb6b7168a41 cargo-1.80.0-x86_64-unknown-linux-gnu.tar.xz'; do
    digest=${row%% *}; name=${row#* }; path=$rust/$name
    [[ -f "$path" && ! -L "$path" ]] || exit 1
    printf '%s  %s\n' "$digest" "$path" | /usr/bin/sha256sum --check --status
done
while IFS=$'\t' read -r package version architecture size digest archive; do
    if [[ $package == package ]]; then continue; fi
    printf 'N1_PROVISION_ARGV\t/usr/bin/dpkg-deb\t--extract\t%s\t/\n' "$ubuntu/$archive"
    if /usr/bin/dpkg-deb --extract "$ubuntu/$archive" /; then status=0; else status=$?; fi
    printf 'N1_PROVISION_STATUS\t%s\t%s\n' "$archive" "$status"
    ((status == 0)) || exit "$status"
done < "$archive_tsv"
staging=$(/usr/bin/mktemp -d /work/n1/tmp/rust-components.XXXXXXXX)
printf 'N1_RUST_STAGING=%s\n' "$staging"
for name in rustc rust-std cargo; do
    archive=$rust/$name-1.80.0-x86_64-unknown-linux-gnu.tar.xz
    /bin/tar --extract --xz --file "$archive" --directory "$staging"
    installer=$staging/$name-1.80.0-x86_64-unknown-linux-gnu/install.sh
    [[ -f "$installer" && ! -L "$installer" ]] || exit 1
    printf 'N1_PROVISION_ARGV\t/bin/sh\t%s\t--prefix=/opt/n1-rust\t--disable-ldconfig\n' "$installer"
    if /bin/sh "$installer" --prefix=/opt/n1-rust --disable-ldconfig; then status=0; else status=$?; fi
    printf 'N1_PROVISION_STATUS\t%s\t%s\n' "$name" "$status"
    ((status == 0)) || exit "$status"
done
printf '%s\n' 'N1-TL1 archive application complete; independent filesystem projection remains required.'
