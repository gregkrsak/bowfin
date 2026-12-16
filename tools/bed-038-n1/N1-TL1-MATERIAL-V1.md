# BED-038 N1-TL1 Material Manifest V1

**Manifest ID:** `N1-TL1-MATERIAL-V1`
**Status:** normative input appendix for `B38-N1-FC3`; not build or execution evidence
**Resolved:** 2026-11-08 UTC

## 1. Immutable parent inputs

| Input | Exact identity |
|---|---|
| OCI image | `docker.io/library/ubuntu@sha256:78d4744ead1f5b19b04d0df558ab182a5300903900755e515b2ca4d10eb2044d`, `linux/amd64` |
| OCI config | 2,052 bytes; SHA-256 `d9b8c34d61a9b9a3c44cab883d7d2f2619d674966ab520186f799cf32e3e0377` |
| OCI layer | 29,767,612 bytes; SHA-256 `7a48b8f0e5c73d0cc2a85b008978396aa19d253dc1b96fdb0b769ee6dcbeca4a` |
| Base `var/lib/dpkg/status` | 87,199 bytes; SHA-256 `2a15ffae5c7538bd7cbf0d30fd45ba6304719b8bce916c8a1d7ab7899e4f2c7f` |
| Rust channel manifest | `channel-rust-1.80.0.toml`, 2024-07-25; SHA-256 `e9e37f18ace35528c48463bd16158e6e4445684d497febaa3127509dbf25701e` |
| Rust compiler component | `rustc-1.80.0-x86_64-unknown-linux-gnu.tar.xz`; SHA-256 `ef1692e3d67236868d32ef26f96f47792b1c3a3f9747bbe05c63742464307c4f` |
| Rust standard-library component | `rust-std-1.80.0-x86_64-unknown-linux-gnu.tar.xz`; SHA-256 `c722cba93c9627e04a6a5ecc749cde9dda39f15e4d02fb6ae8d0b27e02e6488a` |
| Cargo component | `cargo-1.80.0-x86_64-unknown-linux-gnu.tar.xz`; SHA-256 `5602ba863f5276cfaa7ed3a8dd94d187fbd0319a1b4bbb9284e77fb6b7168a41` |

The OCI layer fixes the starting root filesystem, including glibc `2.39-0ubuntu8.9`, `libgcc-s1` and `libstdc++6` `14.2.0-4ubuntu2~24.04.1`, and their already-installed dependency closure. The 55 archives below are the complete no-recommends addition selected against that exact base status. Their aggregate size is 127,280,630 bytes. Ubuntu Rust 1.80.1 and its Cargo/library closure are not selected.

## 2. Complete Ubuntu archive addition

| Package | Version | Arch | Bytes | SHA-256 | Archive |
|---|---|---|---:|---|---|
| `binutils-common` | `2.42-4ubuntu2.10` | `amd64` | 240286 | `d136073f5e2153f3df11c1d08d66727b9466b28ff483f50085f14bbe3464b5ee` | `binutils-common_2.42-4ubuntu2.10_amd64.deb` |
| `binutils-x86-64-linux-gnu` | `2.42-4ubuntu2.10` | `amd64` | 2462744 | `1e510a15f30208d39edcd840e48f26a77bbca7c417805eeccb1e3f7de198ef29` | `binutils-x86-64-linux-gnu_2.42-4ubuntu2.10_amd64.deb` |
| `binutils` | `2.42-4ubuntu2.10` | `amd64` | 18154 | `b3b5a84181a38fd191820b2cdcc1a3eeb1cd6333ad472f2092f96e81047e9c74` | `binutils_2.42-4ubuntu2.10_amd64.deb` |
| `cpp-14-x86-64-linux-gnu` | `14.2.0-4ubuntu2~24.04.1` | `amd64` | 11894642 | `57a15d7740b39a6719e04a633e3471c6811adf1597f0797bef5e0501fc7ad7c2` | `cpp-14-x86-64-linux-gnu_14.2.0-4ubuntu2~24.04.1_amd64.deb` |
| `cpp-14` | `14.2.0-4ubuntu2~24.04.1` | `amd64` | 1038 | `4bc737f3aa5275dc4468f08119443a17f4a0ca87731f83cee4a187eda5bd862b` | `cpp-14_14.2.0-4ubuntu2~24.04.1_amd64.deb` |
| `gcc-14-x86-64-linux-gnu` | `14.2.0-4ubuntu2~24.04.1` | `amd64` | 23429388 | `863df95a0d9f21d2bdb24696d04cf5032c9cb0f87d20e78a57b04add2cb21f16` | `gcc-14-x86-64-linux-gnu_14.2.0-4ubuntu2~24.04.1_amd64.deb` |
| `gcc-14` | `14.2.0-4ubuntu2~24.04.1` | `amd64` | 522006 | `4fd974528294841c5a7d18d40dd7abb0788b3d80853970ed2d009c4172b845f4` | `gcc-14_14.2.0-4ubuntu2~24.04.1_amd64.deb` |
| `libasan8` | `14.2.0-4ubuntu2~24.04.1` | `amd64` | 3026656 | `8321aac6230fa1da320e76eb6288b7436164624aec449ed3933ea6c4cc86daac` | `libasan8_14.2.0-4ubuntu2~24.04.1_amd64.deb` |
| `libatomic1` | `14.2.0-4ubuntu2~24.04.1` | `amd64` | 10466 | `fe49cbbc7be753528380c724a8eef5f1e31dffa9221f692c5069048d81c7449d` | `libatomic1_14.2.0-4ubuntu2~24.04.1_amd64.deb` |
| `libbinutils` | `2.42-4ubuntu2.10` | `amd64` | 576834 | `064dce00ce94e1fc2d33779cb0071088f4c8aac79e85345f2e78a020f7d14699` | `libbinutils_2.42-4ubuntu2.10_amd64.deb` |
| `libbrotli1` | `1.1.0-2ubuntu0.1` | `amd64` | 330968 | `70b188a86d81f30d7510aab30e25d638ed5037dded6691af1533952b71ac61de` | `libbrotli1_1.1.0-2ubuntu0.1_amd64.deb` |
| `libbsd0` | `0.12.1-1build1.1` | `amd64` | 41238 | `f3857b0863ac5cfd4263e9bf6cfb1d4be88d5321e4070d5bc2b62b0949e6c86f` | `libbsd0_0.12.1-1build1.1_amd64.deb` |
| `libc-dev-bin` | `2.39-0ubuntu8.9` | `amd64` | 20402 | `77db23aba4582d034d9a95e4818a16e7e51a2d4fb17a9204439688e288d67f4c` | `libc-dev-bin_2.39-0ubuntu8.9_amd64.deb` |
| `libc6-dev` | `2.39-0ubuntu8.9` | `amd64` | 2125612 | `e13d5fcc1b2a86f75bca8e0026a8e39f24fe97ca86e92be79991f8697eb1306f` | `libc6-dev_2.39-0ubuntu8.9_amd64.deb` |
| `libcc1-0` | `14.2.0-4ubuntu2~24.04.1` | `amd64` | 48002 | `454456436ca767817a860557263d7cc2489f0a410f03efff4c0bb236d579ec09` | `libcc1-0_14.2.0-4ubuntu2~24.04.1_amd64.deb` |
| `libcrypt-dev` | `1:4.4.36-4build1` | `amd64` | 111780 | `2edff420ef80b4a3f3751e65c33423ef30e563122a58b759e4854ea8d84ba1b1` | `libcrypt-dev_1%3a4.4.36-4build1_amd64.deb` |
| `libctf-nobfd0` | `2.42-4ubuntu2.10` | `amd64` | 98012 | `da352eb7fa6c4369d2a6c1e5e680f574eda2e38576563326b18d9e47e61c4078` | `libctf-nobfd0_2.42-4ubuntu2.10_amd64.deb` |
| `libctf0` | `2.42-4ubuntu2.10` | `amd64` | 94474 | `7ec86d697c3668503c85f308a6832f092075b5880ad002f22185264da0bd4645` | `libctf0_2.42-4ubuntu2.10_amd64.deb` |
| `libcurl4t64` | `8.5.0-2ubuntu10.16` | `amd64` | 344412 | `8196381b41f0078083a2a52b43f7e7ca9b0b79e5325451bf3948e4af7693cd8d` | `libcurl4t64_8.5.0-2ubuntu10.16_amd64.deb` |
| `libedit2` | `3.1-20230828-1build1` | `amd64` | 97586 | `3afbc8ddf835049dd4d88275b9d13680e4c4cdd59e191cbd63424152cc08e00e` | `libedit2_3.1-20230828-1build1_amd64.deb` |
| `libgcc-14-dev` | `14.2.0-4ubuntu2~24.04.1` | `amd64` | 2820054 | `055dfa5fa7448fe20ad2f3832df2edd2b0ffca7f8a6c5fbbc5576dc61b2eb8b7` | `libgcc-14-dev_14.2.0-4ubuntu2~24.04.1_amd64.deb` |
| `libgomp1` | `14.2.0-4ubuntu2~24.04.1` | `amd64` | 148062 | `e8a95ec58125b4933597f30ff56c2ae10edf90f287262e366d4b6edea3019144` | `libgomp1_14.2.0-4ubuntu2~24.04.1_amd64.deb` |
| `libgprofng0` | `2.42-4ubuntu2.10` | `amd64` | 848684 | `1b7e3c2fc162e8358ca6e5a3fffdb4d0d632f790630323215841bb36a63c0ab8` | `libgprofng0_2.42-4ubuntu2.10_amd64.deb` |
| `libgssapi-krb5-2` | `1.20.1-6ubuntu2.10` | `amd64` | 142830 | `0d4a0187bcdbbe3e6a10bfa574100087d12052d0d0ef28614fd6210021c587b2` | `libgssapi-krb5-2_1.20.1-6ubuntu2.10_amd64.deb` |
| `libhwasan0` | `14.2.0-4ubuntu2~24.04.1` | `amd64` | 1640706 | `2195318cfe68fe16b601913ef7b33c9a900372f57861643fdc9ae6fef84534cd` | `libhwasan0_14.2.0-4ubuntu2~24.04.1_amd64.deb` |
| `libicu74` | `74.2-1ubuntu3.1` | `amd64` | 10860078 | `c9a70989678660eed9a1e904c74fa043da8bec8e2036856fc16e31ced79b04f8` | `libicu74_74.2-1ubuntu3.1_amd64.deb` |
| `libisl23` | `0.26-3build1.1` | `amd64` | 679812 | `4e040926e50fb961fae9bf95660189d468336a4a17bc321872c434fc8f777e7f` | `libisl23_0.26-3build1.1_amd64.deb` |
| `libitm1` | `14.2.0-4ubuntu2~24.04.1` | `amd64` | 29702 | `1fca498129dd3510294809d77ee754f72a9de281111200e9b7b9a5adf37faa9f` | `libitm1_14.2.0-4ubuntu2~24.04.1_amd64.deb` |
| `libjansson4` | `2.14-2build2` | `amd64` | 32830 | `0cf79113f5d193ce9af2be2ff4b2c3b30dd4e55a0b6c47f7d28f6c849ff3aa60` | `libjansson4_2.14-2build2_amd64.deb` |
| `libk5crypto3` | `1.20.1-6ubuntu2.10` | `amd64` | 81944 | `273f7cc95a68d927d7f71c3e78b7717a16a8d86e646a206bae7bf797150ae9db` | `libk5crypto3_1.20.1-6ubuntu2.10_amd64.deb` |
| `libkeyutils1` | `1.6.3-3build1` | `amd64` | 9490 | `0679f198b0128179e46cdf956fb2022c23c758664c00bc8efa0382d509683a8a` | `libkeyutils1_1.6.3-3build1_amd64.deb` |
| `libkrb5-3` | `1.20.1-6ubuntu2.10` | `amd64` | 347568 | `60b48c5a3233f1d8caba30d6573edc8e131911ab6d63adcd664f7cbe62708362` | `libkrb5-3_1.20.1-6ubuntu2.10_amd64.deb` |
| `libkrb5support0` | `1.20.1-6ubuntu2.10` | `amd64` | 34942 | `9224ede3246a82a845ea97652ecfae57f88e8d8f520d8a186f9157167574fb34` | `libkrb5support0_1.20.1-6ubuntu2.10_amd64.deb` |
| `libldap2` | `2.6.10+dfsg-0ubuntu0.24.04.1` | `amd64` | 197620 | `7f3f8e565401256f21d5aa562c9f92dbb63537b73aaea6283e4db5264f1598f4` | `libldap2_2.6.10+dfsg-0ubuntu0.24.04.1_amd64.deb` |
| `libllvm18` | `1:18.1.3-1ubuntu1` | `amd64` | 27518500 | `af6197096ce3b89aab86de59f01c1b5feb008b2ae1514a03906c0664edb8b0b1` | `libllvm18_1%3a18.1.3-1ubuntu1_amd64.deb` |
| `liblsan0` | `14.2.0-4ubuntu2~24.04.1` | `amd64` | 1321652 | `dc0c2a1a053e833ba4d71e1ec2ba4244fe301761ad4a91d6725f927a52d86a14` | `liblsan0_14.2.0-4ubuntu2~24.04.1_amd64.deb` |
| `libmpc3` | `1.3.1-1build1.1` | `amd64` | 54636 | `cebe6098bb3d66fdacac9dc6fe406a651216d9c00f27c3f9c159d15d96cdf864` | `libmpc3_1.3.1-1build1.1_amd64.deb` |
| `libmpfr6` | `4.2.1-1build1.1` | `amd64` | 353020 | `aebc1c8b69a1f98bb43dfc268daecd181116dbf40b13ee4e822eb4bdd52b493a` | `libmpfr6_4.2.1-1build1.1_amd64.deb` |
| `libnghttp2-14` | `1.59.0-1ubuntu0.4` | `amd64` | 74590 | `73adcbb9df32cd7c9d46b1c7598bbbbcf249be705d62d966694cfc9976a15dfe` | `libnghttp2-14_1.59.0-1ubuntu0.4_amd64.deb` |
| `libpfm4` | `4.13.0+git32-g0d4ed0e-1` | `amd64` | 413816 | `037cdd0aad754b70df1df39aae34a9f857daa78fdfa132673b476c256e33ad52` | `libpfm4_4.13.0+git32-g0d4ed0e-1_amd64.deb` |
| `libpsl5t64` | `0.21.2-1.1build1` | `amd64` | 57072 | `a6c85d1303ae90b6a3209d73c4f047f82c27cdc963c48adfd95dd7abca64f039` | `libpsl5t64_0.21.2-1.1build1_amd64.deb` |
| `libquadmath0` | `14.2.0-4ubuntu2~24.04.1` | `amd64` | 153316 | `dc8f0ca542e09d662f29370c8393c016440dd4bc5c996c5fcc19f632b63ce3b0` | `libquadmath0_14.2.0-4ubuntu2~24.04.1_amd64.deb` |
| `librtmp1` | `2.4+20151223.gitfa8646d.1-2build7` | `amd64` | 56342 | `967a39dbc14236d1580ede01d80fd78444668572e716734e1ac66c175052594e` | `librtmp1_2.4+20151223.gitfa8646d.1-2build7_amd64.deb` |
| `libsasl2-2` | `2.1.28+dfsg1-5ubuntu3.1` | `amd64` | 53194 | `eda097f98dcb3a08b9ce157d6191d140e4885c1cba47b683c94b8ca45e88f458` | `libsasl2-2_2.1.28+dfsg1-5ubuntu3.1_amd64.deb` |
| `libsasl2-modules-db` | `2.1.28+dfsg1-5ubuntu3.1` | `amd64` | 20354 | `1f13548b1774cd9c70c50b8c3267204a101334a4d2f979338896ba5a4c6f81b8` | `libsasl2-modules-db_2.1.28+dfsg1-5ubuntu3.1_amd64.deb` |
| `libsframe1` | `2.42-4ubuntu2.10` | `amd64` | 15724 | `72093fb456864db55f1352bfa5e952a94f7abaff64e71dff1fbf001db1984564` | `libsframe1_2.42-4ubuntu2.10_amd64.deb` |
| `libssh-4` | `0.10.6-2ubuntu0.5` | `amd64` | 191284 | `2448ce5f99e49721d12f8b227f2472dd08ed7a78184dd819fd03a42693024a16` | `libssh-4_0.10.6-2ubuntu0.5_amd64.deb` |
| `libtsan2` | `14.2.0-4ubuntu2~24.04.1` | `amd64` | 2771910 | `8cbcc9b3ae5ef23b449383d47a9035b27596e307d7dce7df9b83d47a7acd1d91` | `libtsan2_14.2.0-4ubuntu2~24.04.1_amd64.deb` |
| `libubsan1` | `14.2.0-4ubuntu2~24.04.1` | `amd64` | 1183812 | `a16dea3abe2dcac99bcfae27e7e5672fde64573c3c170dcb0cd55631238f9814` | `libubsan1_14.2.0-4ubuntu2~24.04.1_amd64.deb` |
| `libxml2` | `2.9.14+dfsg-1.3ubuntu3.10` | `amd64` | 763592 | `c5a065f85c1e6f605741e365e40cad71c3ceb0e85e2791400bd35b8896e12ad1` | `libxml2_2.9.14+dfsg-1.3ubuntu3.10_amd64.deb` |
| `linux-libc-dev` | `6.8.0-149.149` | `amd64` | 1698546 | `e4b7b9c5023ba727908868661e1113d28ed9b68e47aed00e314723dad4b2b31d` | `linux-libc-dev_6.8.0-149.149_amd64.deb` |
| `llvm-18-linker-tools` | `1:18.1.3-1ubuntu1` | `amd64` | 1313500 | `50f0bcfa784e42f8bf0eac31aeb6a20798fb6174cc31efe021f12ae71af91b23` | `llvm-18-linker-tools_1%3a18.1.3-1ubuntu1_amd64.deb` |
| `llvm-18-runtime` | `1:18.1.3-1ubuntu1` | `amd64` | 538178 | `1ad04ff658929491f8bf30fcf6454e07b1815a2b04164f1894156e92c91ef895` | `llvm-18-runtime_1%3a18.1.3-1ubuntu1_amd64.deb` |
| `llvm-18` | `1:18.1.3-1ubuntu1` | `amd64` | 25291124 | `139cb82e16e75fcdd4a56562804ff9bfb482b65d0929580d621d28088075a27e` | `llvm-18_1%3a18.1.3-1ubuntu1_amd64.deb` |
| `rpcsvc-proto` | `1.4.2-0ubuntu7` | `amd64` | 67446 | `7eb710fe148d224c159ddec1ceb0ba53ead52a80a6793dcdae1474acf20d8f71` | `rpcsvc-proto_1.4.2-0ubuntu7_amd64.deb` |

## 3. Deterministic material projection

Provisioning verifies the OCI descriptors, the base `status` identity, every archive byte count and SHA-256 above, and the three official Rust component hashes before extraction. It then:

1. extracts the single OCI layer;
2. applies all 55 `.deb` payloads with the base image's `/usr/bin/dpkg-deb --extract` in bytewise-C lexicographic archive-name order, without APT resolution, package configuration, maintainer scripts, or recommendations;
3. runs the three authenticated Rust component `install.sh` programs in order `rustc`, `rust-std`, `cargo`, with `--prefix=/opt/n1-rust --disable-ldconfig`; and
4. produces a path/type/mode/symlink-target/size/SHA-256 projection for every producer, startup/link input, recursively resolved producer dependency, Rust sysroot file, and final-executable dependency.

The build phase begins only if that projection matches the expected manifest produced from these exact parents. An archive, path, symlink, producer, startup object, DSO, or dependency that is absent, extra, or differently identified rejects. Repository metadata and mirror location are discovery aids only; the fixed bytes above are authority.

The build runs with no network and cannot invoke APT, package resolution, `dpkg --configure`, maintainer scripts, rustup, curl, git dependency fetch, or another installer. This manifest selects development material only. It does not claim that a compiler build, final link, import inspection, or semantic matrix has run.
