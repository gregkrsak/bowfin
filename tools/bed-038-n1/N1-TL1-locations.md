# N1-TL1 proposed archive locations

`N1-TL1-locations.tsv` is source data for addressing the fixed archives in the
official Ubuntu snapshot. It is not a package-selection, version, availability,
or content authority. The selected archive sizes and SHA-256 values remain those
of the original 13,061-byte material record. Every acquired archive must match
those frozen identities. An unavailable or changed snapshot object is a failure.

Pool paths were selected from official Ubuntu package or source-family pages,
including the following. Page versions and architecture may differ from the
frozen selection; their use establishes only a proposed source-family path.

- <https://packages.ubuntu.com/noble-updates/amd64/binutils-common/download>
- <https://packages.ubuntu.com/noble-updates/amd64/cpp-14/download>
- <https://packages.ubuntu.com/noble-updates/amd64/libgcc-14-dev/download>
- <https://packages.ubuntu.com/source/noble/all/gcc-14> (the source page lists
  `libitm1`, `libtsan2`, and `libubsan1` among the binary packages)
- <https://packages.ubuntu.com/noble-updates/amd64/libc6-dev/download>
- <https://packages.ubuntu.com/noble/arm64/libbsd0/download>
- <https://packages.ubuntu.com/noble/armhf/libcrypt-dev/download>
- <https://packages.ubuntu.com/jammy/amd64/libedit2/download>
- <https://packages.ubuntu.com/jammy/amd64/libkeyutils1/download>
- <https://packages.ubuntu.com/jammy/amd64/libnghttp2-14/download>
- <https://packages.ubuntu.com/ca/noble/amd64/libpfm4-dev/download>
- <https://packages.ubuntu.com/en/noble/arm64/libsasl2-modules-db/download>
- <https://packages.ubuntu.com/noble/amd64/libllvm18/download>
- <https://packages.ubuntu.com/noble-updates/amd64/llvm-18-runtime/download>

APT's local epoch encoding in selected archive labels (`%3a`) is omitted from
the corresponding pool filename. This transformation affects addressing only;
the retained local filename, size and digest remain exactly those in the frozen
manifest. No package index or other unlisted metadata is fetched by the runtime
acquisition path. The proposed snapshot paths have **not** been exercised.
