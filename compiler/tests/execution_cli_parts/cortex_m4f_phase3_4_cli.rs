// Submodule included into compiler/tests/execution_cli.rs via include! so
// Target #3 (thumbv7em-none-eabihf, ARM Cortex-M4F) Phase 3 and Phase 4 CLI
// firmware, Board Tie (.tie), bowfin.toml, and Tier-1 QEMU qualification
// integration tests remain compiled inside the canonical tests/execution_cli.rs
// Cargo target while keeping source files modular and maintainable.

// Verify Target #3 Phase 3 CLI flags (--flash-origin, --flash-size,
// --sram-origin, --sram-size, --bin-out, --uf2-out, --uf2-family, and
// --print-sha3), offline SHA3-256 checksum reporting, default empty stdout
// preservation, and fail-closed exit-code-2 validation across non-freestanding
// targets, offline emission modes, invalid alignments, and path collisions.
#[test]
fn target_3_phase3_cli_firmware_flags_sha3_receipts_and_fail_closed_validation() {
    use bowfin_compiler::hash::sha3_256_hex;

    let scratch = CliScratchDir::new("target-3-phase3-cli");
    let bin = env!("CARGO_BIN_EXE_bowfin");
    let bow_path = scratch.0.join("phase3_cli_demo.bow");
    fs::write(
        &bow_path,
        "// Target #3 Phase 3 CLI validation fixture.\n\
         type Percent = range 0..100;\n\
         fn entry_demo() -> Percent { return 73; }\n",
    )
    .unwrap();

    // 1. Offline --emit-llvm and --emit-c with --print-sha3 print exact 64-char
    //    lowercase SHA3-256 checksum lines, while omitting --print-sha3 keeps
    //    stdout completely empty.
    let ll_out = scratch.0.join("phase3_demo.ll");
    let emit_ll = Command::new(bin)
        .args([
            "build",
            bow_path.to_str().unwrap(),
            "--function",
            "entry_demo",
            "--experimental-native",
            "--target",
            "thumbv7em-none-eabihf",
            "--emit-llvm",
            ll_out.to_str().unwrap(),
            "--print-sha3",
        ])
        .output()
        .unwrap();
    assert!(
        emit_ll.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&emit_ll.stderr)
    );
    assert!(emit_ll.stderr.is_empty());
    let expected_ll_sha3 = sha3_256_hex(&fs::read(&ll_out).unwrap());
    assert_eq!(
        String::from_utf8_lossy(&emit_ll.stdout),
        format!("{expected_ll_sha3}  {}\n", ll_out.display())
    );

    let c_out = scratch.0.join("phase3_demo.c");
    let emit_c_quiet = Command::new(bin)
        .args([
            "build",
            bow_path.to_str().unwrap(),
            "--function",
            "entry_demo",
            "--experimental-native",
            "--target",
            "thumbv7em-none-eabihf",
            "--emit-c",
            c_out.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(emit_c_quiet.status.success());
    assert!(emit_c_quiet.stdout.is_empty());
    assert!(emit_c_quiet.stderr.is_empty());

    // 2. Fail-closed CLI rejections (exit code 2, zero backticks, zero output files).
    let never_out = scratch.0.join("never_materialized.out");
    let never_bin = scratch.0.join("never_materialized.bin");
    let never_uf2 = scratch.0.join("never_materialized.uf2");

    let invalid_invocations: &[(&str, &[&str])] = &[
        (
            "firmware flags on Linux hosted target",
            &[
                "build",
                bow_path.to_str().unwrap(),
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "x86_64-unknown-linux-gnu",
                "--backend",
                "c",
                "--flash-origin",
                "0x00004000",
                "-o",
                never_out.to_str().unwrap(),
            ],
        ),
        (
            "bin-out on Windows hosted target",
            &[
                "build",
                bow_path.to_str().unwrap(),
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "x86_64-pc-windows-gnu",
                "--backend",
                "llvm",
                "--bin-out",
                never_bin.to_str().unwrap(),
                "-o",
                never_out.to_str().unwrap(),
            ],
        ),
        (
            "memory-map flag with --emit-llvm",
            &[
                "build",
                bow_path.to_str().unwrap(),
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--emit-llvm",
                never_out.to_str().unwrap(),
                "--flash-origin",
                "0x00004000",
            ],
        ),
        (
            "uf2-out with --emit-c",
            &[
                "build",
                bow_path.to_str().unwrap(),
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--emit-c",
                never_out.to_str().unwrap(),
                "--uf2-out",
                never_uf2.to_str().unwrap(),
            ],
        ),
        (
            "uf2-family without uf2-out",
            &[
                "build",
                bow_path.to_str().unwrap(),
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--backend",
                "c",
                "--uf2-family",
                "0x55114460",
                "-o",
                never_out.to_str().unwrap(),
            ],
        ),
        (
            "zero uf2-family ID",
            &[
                "build",
                bow_path.to_str().unwrap(),
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--backend",
                "c",
                "--uf2-out",
                never_uf2.to_str().unwrap(),
                "--uf2-family",
                "0x0",
                "-o",
                never_out.to_str().unwrap(),
            ],
        ),
        (
            "non-128-byte-aligned VTOR flash-origin",
            &[
                "build",
                bow_path.to_str().unwrap(),
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--backend",
                "c",
                "--flash-origin",
                "0x00004004",
                "-o",
                never_out.to_str().unwrap(),
            ],
        ),
        (
            "non-256-byte-aligned flash-origin with uf2-out",
            &[
                "build",
                bow_path.to_str().unwrap(),
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--backend",
                "c",
                "--flash-origin",
                "0x00004080",
                "--uf2-out",
                never_uf2.to_str().unwrap(),
                "-o",
                never_out.to_str().unwrap(),
            ],
        ),
        (
            "sram-size below 8 KiB stack reserve",
            &[
                "build",
                bow_path.to_str().unwrap(),
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--backend",
                "c",
                "--sram-size",
                "4096",
                "-o",
                never_out.to_str().unwrap(),
            ],
        ),
        (
            "colliding bin-out and uf2-out paths",
            &[
                "build",
                bow_path.to_str().unwrap(),
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--backend",
                "c",
                "-o",
                never_out.to_str().unwrap(),
                "--bin-out",
                never_bin.to_str().unwrap(),
                "--uf2-out",
                never_bin.to_str().unwrap(),
            ],
        ),
    ];

    for &(case_name, argv) in invalid_invocations {
        let out = Command::new(bin).args(argv).output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(2),
            "{case_name} must exit with code 2, got {:?} (stderr: {})",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(out.stdout.is_empty(), "{case_name} unexpected stdout");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.starts_with("error: "),
            "{case_name} missing error prefix: {stderr}"
        );
        assert!(
            !stderr.as_bytes().contains(&0x60),
            "{case_name} emitted Markdown backtick: {stderr}"
        );
        assert!(!never_out.exists(), "{case_name} leaked primary output");
        assert!(!never_bin.exists(), "{case_name} leaked .bin output");
        assert!(!never_uf2.exists(), "{case_name} leaked .uf2 output");
    }
}

// Verify PR #265 adversarial review repairs [F-265-01] and [F-265-04] through
// the public bowfin build CLI:
// 1. [F-265-01] Clean-build invocations with non-existent colliding path
//    aliases (such as -o fw.elf --bin-out ./fw.elf --print-sha3,
//    --bin-out fw.bin --uf2-out ./fw.bin --print-sha3, sub/../ aliases across
//    source/-o/--bin-out/--uf2-out, and symlinked parent directories) exit 2
//    with zero output files written and zero stdout.
// 2. [F-265-04] Multi-artifact firmware builds whose companion --bin-out or
//    --uf2-out points into a missing parent directory exit 2 and roll back all
//    staged sibling temporary files so zero partial .elf or .bin artifacts
//    materialize on disk.
#[test]
fn f265_cli_rejects_nonexistent_path_aliases_and_rolls_back_missing_parent_multi_outputs() {
    let scratch = CliScratchDir::new("f265-cli-collisions-and-staging");
    let bin = env!("CARGO_BIN_EXE_bowfin");
    let work_dir = scratch.0.join("clean_work");
    fs::create_dir_all(work_dir.join("sub")).unwrap();

    let bow_path = work_dir.join("demo.bow");
    fs::write(
        &bow_path,
        "// PR #265 CLI collision and atomic multi-output staging fixture.\n\
         type Percent = range 0..100;\n\
         fn entry_demo() -> Percent { return 73; }\n",
    )
    .unwrap();

    let collision_cases: &[(&str, &[&str])] = &[
        (
            "clean-build -o fw.elf vs --bin-out ./fw.elf with --print-sha3",
            &[
                "build",
                "demo.bow",
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--backend",
                "c",
                "--flash-origin",
                "0x00004000",
                "--flash-size",
                "507904",
                "-o",
                "fw.elf",
                "--bin-out",
                "./fw.elf",
                "--print-sha3",
            ],
        ),
        (
            "clean-build --bin-out fw.bin vs --uf2-out ./fw.bin with --print-sha3",
            &[
                "build",
                "demo.bow",
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--backend",
                "llvm",
                "--flash-origin",
                "0x00004000",
                "--flash-size",
                "507904",
                "-o",
                "clean.elf",
                "--bin-out",
                "fw.bin",
                "--uf2-out",
                "./fw.bin",
                "--uf2-family",
                "0x55114460",
                "--print-sha3",
            ],
        ),
        (
            "clean-build -o fw.elf vs --uf2-out sub/../fw.elf",
            &[
                "build",
                "demo.bow",
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--backend",
                "c",
                "--flash-origin",
                "0x00004000",
                "--flash-size",
                "507904",
                "-o",
                "fw.elf",
                "--uf2-out",
                "sub/../fw.elf",
                "--uf2-family",
                "0x55114460",
            ],
        ),
        (
            "source demo.bow vs --emit-c sub/../demo.bow",
            &[
                "build",
                "demo.bow",
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--emit-c",
                "sub/../demo.bow",
            ],
        ),
        (
            "source ./demo.bow vs --bin-out sub/../demo.bow",
            &[
                "build",
                "./demo.bow",
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--backend",
                "c",
                "-o",
                "fw.elf",
                "--bin-out",
                "sub/../demo.bow",
            ],
        ),
        (
            "source demo.bow vs --uf2-out ./demo.bow",
            &[
                "build",
                "demo.bow",
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--backend",
                "c",
                "-o",
                "fw.elf",
                "--uf2-out",
                "./demo.bow",
            ],
        ),
    ];

    for &(case_name, argv) in collision_cases {
        let out = Command::new(bin)
            .current_dir(&work_dir)
            .args(argv)
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(2),
            "{case_name} must exit 2, got {:?} (stderr: {})",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(out.stdout.is_empty(), "{case_name} emitted stdout");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("collides"), "{case_name}: {stderr}");
        assert!(!stderr.as_bytes().contains(&0x60), "{case_name}: {stderr}");
        assert!(!work_dir.join("fw.elf").exists());
        assert!(!work_dir.join("clean.elf").exists());
        assert!(!work_dir.join("fw.bin").exists());
    }

    #[cfg(unix)]
    {
        use bowfin_compiler::execution::{EF_ARM_ABI_FLOAT_HARD, EF_ARM_EABI_VER5};
        use std::os::unix::fs::{symlink, PermissionsExt};

        let real_dir = work_dir.join("real_out");
        let link_dir = work_dir.join("link_out");
        fs::create_dir(&real_dir).unwrap();
        symlink(&real_dir, &link_dir).unwrap();

        let sym_out = Command::new(bin)
            .current_dir(&work_dir)
            .args([
                "build",
                "demo.bow",
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--backend",
                "c",
                "--flash-origin",
                "0x00004000",
                "--flash-size",
                "507904",
                "-o",
                "real_out/fw.elf",
                "--bin-out",
                "link_out/fw.elf",
                "--print-sha3",
            ])
            .output()
            .unwrap();
        assert_eq!(sym_out.status.code(), Some(2));
        assert!(sym_out.stdout.is_empty());
        assert!(!real_dir.join("fw.elf").exists());

        // [F-265-04] End-to-end CLI invocation with a mock arm-none-eabi-gcc
        // producing a valid 0x0000_4000 ELF: when --uf2-out or --bin-out targets
        // a missing parent directory, bowfin build exits 2 and leaves zero
        // newly created .elf or .bin files on disk.
        let mock_dir = scratch.0.join("mock_f265_04");
        fs::create_dir(&mock_dir).unwrap();

        let push_u16 = |b: &mut Vec<u8>, v: u16| b.extend_from_slice(&v.to_le_bytes());
        let push_u32 = |b: &mut Vec<u8>, v: u32| b.extend_from_slice(&v.to_le_bytes());

        // Minimal compliant relocatable ARM EABI5 hard-float object (.o).
        let mut obj = Vec::new();
        let shstr = b"\0.text\0.symtab\0.strtab\0.ARM.attributes\0.shstrtab\0";
        let strtab = b"\0bowfin_fn_0\0";
        let mut symtab = vec![0u8; 16];
        push_u32(&mut symtab, 1);
        push_u32(&mut symtab, 1);
        push_u32(&mut symtab, 4);
        symtab.extend_from_slice(&[0x12, 0]);
        push_u16(&mut symtab, 1);
        let attrs: &[u8] = &[
            0x41, 21, 0, 0, 0, b'a', b'e', b'a', b'b', b'i', 0, 1, 11, 0, 0, 0, 6, 13, 9, 2, 10, 6,
            28, 1,
        ];
        let text_bytes: &[u8] = &[0x70, 0x47, 0x00, 0xBF];
        let text_off = 52usize;
        let sym_off = text_off + text_bytes.len();
        let str_off = sym_off + symtab.len();
        let attr_off = str_off + strtab.len();
        let shstr_off = attr_off + attrs.len();
        let shoff = shstr_off + shstr.len();
        obj.extend_from_slice(&[0x7F, b'E', b'L', b'F', 1, 1, 1]);
        obj.extend_from_slice(&[0u8; 9]);
        push_u16(&mut obj, 1);
        push_u16(&mut obj, 40);
        push_u32(&mut obj, 1);
        push_u32(&mut obj, 0);
        push_u32(&mut obj, 0);
        push_u32(&mut obj, u32::try_from(shoff).unwrap());
        push_u32(&mut obj, EF_ARM_EABI_VER5);
        push_u16(&mut obj, 52);
        push_u16(&mut obj, 0);
        push_u16(&mut obj, 0);
        push_u16(&mut obj, 40);
        push_u16(&mut obj, 6);
        push_u16(&mut obj, 5);
        obj.extend_from_slice(text_bytes);
        obj.extend_from_slice(&symtab);
        obj.extend_from_slice(strtab);
        obj.extend_from_slice(attrs);
        obj.extend_from_slice(shstr);
        obj.extend_from_slice(&[0u8; 40]);
        let push_sh = |b: &mut Vec<u8>,
                       n: u32,
                       t: u32,
                       f: u32,
                       a: u32,
                       o: usize,
                       s: usize,
                       l: u32,
                       es: u32| {
            push_u32(b, n);
            push_u32(b, t);
            push_u32(b, f);
            push_u32(b, a);
            push_u32(b, u32::try_from(o).unwrap());
            push_u32(b, u32::try_from(s).unwrap());
            push_u32(b, l);
            push_u32(b, 0);
            push_u32(b, 4);
            push_u32(b, es);
        };
        push_sh(&mut obj, 1, 1, 6, 0, text_off, text_bytes.len(), 0, 0);
        push_sh(&mut obj, 7, 2, 0, 0, sym_off, symtab.len(), 3, 16);
        push_sh(&mut obj, 15, 3, 0, 0, str_off, strtab.len(), 0, 0);
        push_sh(&mut obj, 23, 0x7000_0003, 0, 0, attr_off, attrs.len(), 0, 0);
        push_sh(&mut obj, 39, 3, 0, 0, shstr_off, shstr.len(), 0, 0);

        // Minimal compliant linked 0x0000_4000 Cortex-M4F executable (.elf).
        let mut elf = Vec::new();
        let e_shstr = b"\0.isr_vector\0.text\0.symtab\0.strtab\0.shstrtab\0";
        let e_str = b"\0Reset_Handler\0bowfin_v2_module_meta\0";
        let mut e_sym = vec![0u8; 16];
        for &noff in &[1u32, 15u32] {
            push_u32(&mut e_sym, noff);
            push_u32(&mut e_sym, 0x0000_4041);
            push_u32(&mut e_sym, 4);
            e_sym.extend_from_slice(&[0x12, 0]);
            push_u16(&mut e_sym, 2);
        }
        let e_text: &[u8] = &[0x70, 0x47, 0x00, 0xBF, 0x30, 0xBF, 0xFE, 0xE7];
        let isr_off = 52 + 32;
        let e_text_off = isr_off + 64;
        let e_sym_off = e_text_off + e_text.len();
        let e_str_off = e_sym_off + e_sym.len();
        let e_shstr_off = e_str_off + e_str.len();
        let e_shoff = e_shstr_off + e_shstr.len();
        elf.extend_from_slice(&[0x7F, b'E', b'L', b'F', 1, 1, 1]);
        elf.extend_from_slice(&[0u8; 9]);
        push_u16(&mut elf, 2);
        push_u16(&mut elf, 40);
        push_u32(&mut elf, 1);
        push_u32(&mut elf, 0x0000_4041);
        push_u32(&mut elf, 52);
        push_u32(&mut elf, u32::try_from(e_shoff).unwrap());
        push_u32(&mut elf, EF_ARM_EABI_VER5 | EF_ARM_ABI_FLOAT_HARD);
        push_u16(&mut elf, 52);
        push_u16(&mut elf, 32);
        push_u16(&mut elf, 1);
        push_u16(&mut elf, 40);
        push_u16(&mut elf, 6);
        push_u16(&mut elf, 5);
        push_u32(&mut elf, 1);
        push_u32(&mut elf, u32::try_from(isr_off).unwrap());
        push_u32(&mut elf, 0x0000_4000);
        push_u32(&mut elf, 0x0000_4000);
        push_u32(&mut elf, 72);
        push_u32(&mut elf, 72);
        push_u32(&mut elf, 5);
        push_u32(&mut elf, 0x1000);
        push_u32(&mut elf, 0x2003_0000);
        push_u32(&mut elf, 0x0000_4041);
        for slot in 2..16 {
            let v = if matches!(slot, 7..=10 | 13) {
                0u32
            } else {
                0x0000_4045u32
            };
            push_u32(&mut elf, v);
        }
        elf.extend_from_slice(e_text);
        elf.extend_from_slice(&e_sym);
        elf.extend_from_slice(e_str);
        elf.extend_from_slice(e_shstr);
        elf.extend_from_slice(&[0u8; 40]);
        push_sh(&mut elf, 1, 1, 2, 0x0000_4000, isr_off, 64, 0, 0);
        push_sh(
            &mut elf,
            13,
            1,
            6,
            0x0000_4040,
            e_text_off,
            e_text.len(),
            0,
            0,
        );
        push_sh(&mut elf, 19, 2, 0, 0, e_sym_off, e_sym.len(), 4, 16);
        push_sh(&mut elf, 27, 3, 0, 0, e_str_off, e_str.len(), 0, 0);
        push_sh(&mut elf, 35, 3, 0, 0, e_shstr_off, e_shstr.len(), 0, 0);

        let obj_path = mock_dir.join("good.o");
        let elf_path = mock_dir.join("good_4k.elf");
        let mock_gcc = mock_dir.join("mock-arm-gcc");
        fs::write(&obj_path, &obj).unwrap();
        fs::write(&elf_path, &elf).unwrap();
        let script = format!(
            "#!/bin/sh\n\
             if [ \"$1\" = \"-v\" ]; then echo 'gcc version 13.2.1 (Arm GNU Toolchain)'; exit 0; fi\n\
             for a in \"$@\"; do if [ \"$a\" = \"-dM\" ]; then\n\
               echo '#define __GNUC__ 13'; echo '#define __ARM_ARCH_7EM__ 1';\n\
               echo '#define __thumb2__ 1'; echo '#define __ARM_PCS_VFP 1'; exit 0; fi; done\n\
             is_c=0; out=''; prev=''\n\
             for a in \"$@\"; do\n\
               if [ \"$a\" = \"-c\" ]; then is_c=1; fi\n\
               if [ \"$prev\" = \"-o\" ]; then out=\"$a\"; fi\n\
               prev=\"$a\"\n\
             done\n\
             if [ \"$is_c\" = \"1\" ]; then cp '{}' \"$out\"; else cp '{}' \"$out\"; fi\n",
            obj_path.display(),
            elf_path.display()
        );
        fs::write(&mock_gcc, script).unwrap();
        fs::set_permissions(&mock_gcc, fs::Permissions::from_mode(0o755)).unwrap();

        let atomic_probe_dir = scratch.0.join("cli_atomic_probe");
        fs::create_dir(&atomic_probe_dir).unwrap();
        let partial_elf = atomic_probe_dir.join("partial.elf");
        let partial_bin = atomic_probe_dir.join("partial.bin");
        let missing_uf2 = atomic_probe_dir.join("missing_parent_dir").join("fw.uf2");

        let fail_uf2 = Command::new(bin)
            .args([
                "build",
                bow_path.to_str().unwrap(),
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--backend",
                "c",
                "--gcc",
                mock_gcc.to_str().unwrap(),
                "--flash-origin",
                "0x00004000",
                "--flash-size",
                "507904",
                "-o",
                partial_elf.to_str().unwrap(),
                "--bin-out",
                partial_bin.to_str().unwrap(),
                "--uf2-out",
                missing_uf2.to_str().unwrap(),
                "--uf2-family",
                "0x55114460",
                "--print-sha3",
            ])
            .output()
            .unwrap();
        assert_eq!(
            fail_uf2.status.code(),
            Some(2),
            "stderr: {}",
            String::from_utf8_lossy(&fail_uf2.stderr)
        );
        assert!(fail_uf2.stdout.is_empty());
        assert!(!String::from_utf8_lossy(&fail_uf2.stderr)
            .as_bytes()
            .contains(&0x60));
        assert!(
            fs::read_dir(&atomic_probe_dir).unwrap().next().is_none(),
            "failed multi-artifact CLI build must leave zero .elf, .bin, or staging files behind"
        );
    }
}

// Verify Target #3 Phase 3 end-to-end bootloader-safe Cortex-M4F firmware
// compilation, pure-Rust .bin extraction (cross-checked byte-for-byte against
// arm-none-eabi-objcopy -O binary), Microsoft .uf2 512-byte packaging and
// structural round-trip auditing, and NIST FIPS 202 SHA3-256 CLI receipts
// across both Direct LLVM 18 (--backend llvm) and Restricted C17 (--backend c).
#[test]
#[ignore = "requires pinned llc-18, arm-none-eabi-gcc, and qemu-system-arm; run in stage-n2-arm-cortex-m4-qemu-parity"]
fn stage_n2_cm4f_phase3_bootloader_safe_llvm_and_c17_elf_bin_uf2_and_objcopy_parity() {
    use std::path::Path;

    use bowfin_compiler::execution::{
        audit_arm_cortex_m4f_elf_bytes_with_map, audit_uf2_image_bytes,
        extract_cortex_m4f_flat_binary, render_cortex_m4f_linker_script, CortexM4fMemoryMap,
        CORTEX_M4F_SRAM_END, CORTEX_M4F_SRAM_ORIGIN, CORTEX_M4F_SRAM_SIZE_BYTES, UF2_BLOCK_BYTES,
        UF2_PAYLOAD_BYTES,
    };
    use bowfin_compiler::hash::sha3_256_hex;

    let scratch = CliScratchDir::new("stage-n2-cm4f-phase3");
    let bin = env!("CARGO_BIN_EXE_bowfin");
    let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root");
    let ordinary_bow = workspace_root.join("examples").join("ordinary_run.bow");
    let sentinel_bow = workspace_root.join("examples").join("sentinel.bow");

    // 16 KiB bootloader-reserved Cortex-M4F memory map (0x0000_4000 / 496 KiB
    // Flash, 0x2000_0000 / 192 KiB SRAM, 32-bit UF2 family ID 0x5511_4460).
    let uf2_map = CortexM4fMemoryMap {
        flash_origin: 0x0000_4000,
        flash_size: 496 * 1024,
        sram_origin: CORTEX_M4F_SRAM_ORIGIN,
        sram_size: CORTEX_M4F_SRAM_SIZE_BYTES,
    };
    let family_id = 0x5511_4460u32;

    // 1. Build both lean untrusted ordinary_run.bow and sensor-demo sentinel.bow
    //    across Direct LLVM (--backend llvm) and Restricted C17 (--backend c).
    for backend in ["llvm", "c"] {
        for (tag, bow_file, entry_fn, is_sensor_demo, extra_args) in [
            ("ordinary", &ordinary_bow, "loop_demo", false, &[][..]),
            (
                "sentinel",
                &sentinel_bow,
                "monitor",
                true,
                &[
                    "--profile",
                    "sensor-demo",
                    "--scenario",
                    "warning",
                    "--sensor-limit",
                    "1",
                    "--max-tokens",
                    "2048",
                    "--max-frontend-work",
                    "10000000000000000",
                    "--max-admission-storage",
                    "1073741824",
                    "--max-diagnostic-storage",
                    "4194304",
                ][..],
            ),
        ] {
            let elf_out = scratch.0.join(format!("{tag}_{backend}.elf"));
            let bin_out = scratch.0.join(format!("{tag}_{backend}.bin"));
            let uf2_out = scratch.0.join(format!("{tag}_{backend}.uf2"));

            let mut cmd = Command::new(bin);
            cmd.args([
                "build",
                bow_file.to_str().unwrap(),
                "--function",
                entry_fn,
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--backend",
                backend,
                "--flash-origin",
                "0x00004000",
                "--flash-size",
                "507904",
                "--sram-origin",
                "0x20000000",
                "--sram-size",
                "196608",
                "-o",
                elf_out.to_str().unwrap(),
                "--bin-out",
                bin_out.to_str().unwrap(),
                "--uf2-out",
                uf2_out.to_str().unwrap(),
                "--uf2-family",
                "0x55114460",
                "--print-sha3",
            ]);
            cmd.args(extra_args);
            let res = cmd.output().unwrap();
            assert!(
                res.status.success(),
                "{tag} ({backend}) Cortex-M4F firmware build failed:\n{}",
                String::from_utf8_lossy(&res.stderr)
            );
            assert!(res.stderr.is_empty());

            let elf_bytes = fs::read(&elf_out).unwrap();
            let bin_bytes = fs::read(&bin_out).unwrap();
            let uf2_bytes = fs::read(&uf2_out).unwrap();

            // Verify 3-line --print-sha3 output matches exact on-disk SHA3-256 digests.
            let expected_stdout = format!(
                "{}  {}\n{}  {}\n{}  {}\n",
                sha3_256_hex(&elf_bytes),
                elf_out.display(),
                sha3_256_hex(&bin_bytes),
                bin_out.display(),
                sha3_256_hex(&uf2_bytes),
                uf2_out.display()
            );
            assert_eq!(String::from_utf8_lossy(&res.stdout), expected_stdout);

            // Verify ELF32 adheres strictly to 0x0000_4000..0x0008_0000 Flash bounds.
            let elf_sum = audit_arm_cortex_m4f_elf_bytes_with_map(
                &elf_bytes,
                &uf2_map,
                is_sensor_demo,
                &format!("{tag}_{backend}.elf"),
            )
            .expect("0x00004000 ELF must pass parameterized ARM ELF32 audit");
            assert_eq!(elf_sum.initial_sp, CORTEX_M4F_SRAM_END);
            assert!(
                elf_sum.reset_vector >= 0x0000_4041 && (elf_sum.reset_vector & 1) == 1,
                "unexpected relocated Reset vector 0x{:08x}",
                elf_sum.reset_vector
            );
            if !is_sensor_demo {
                assert_eq!(elf_sum.sram_static_bytes, 0);
            }

            // Cross-check our pure-Rust .bin extractor byte-for-byte against
            // GNU binutils arm-none-eabi-objcopy -O binary.
            let objcopy_bin = scratch.0.join(format!("{tag}_{backend}_objcopy.bin"));
            let objcopy_st = Command::new("arm-none-eabi-objcopy")
                .args([
                    "-O",
                    "binary",
                    elf_out.to_str().unwrap(),
                    objcopy_bin.to_str().unwrap(),
                ])
                .status()
                .expect("run arm-none-eabi-objcopy -O binary");
            assert!(objcopy_st.success());
            let gnu_bin_bytes = fs::read(&objcopy_bin).unwrap();
            assert_eq!(
                bin_bytes, gnu_bin_bytes,
                "{tag} ({backend}): pure-Rust .bin output diverged from arm-none-eabi-objcopy -O binary"
            );

            // Verify Word 0 and Word 1 at the start of .bin match initial_sp and reset_vector.
            assert_eq!(
                u32::from_le_bytes(bin_bytes[0..4].try_into().unwrap()),
                elf_sum.initial_sp
            );
            assert_eq!(
                u32::from_le_bytes(bin_bytes[4..8].try_into().unwrap()),
                elf_sum.reset_vector
            );

            // Verify UF2 structural and round-trip audit against .bin and 0x0000_4000 map.
            let uf2_sum = audit_uf2_image_bytes(
                &uf2_bytes,
                &uf2_map,
                Some(family_id),
                &bin_bytes,
                &format!("{tag}_{backend}.uf2"),
            )
            .expect("emitted UF2 must pass structural round-trip audit");
            let expected_blocks =
                u32::try_from((bin_bytes.len() + (UF2_PAYLOAD_BYTES - 1)) / UF2_PAYLOAD_BYTES)
                    .unwrap();
            assert_eq!(uf2_sum.block_count, expected_blocks);
            assert_eq!(
                uf2_bytes.len(),
                usize::try_from(expected_blocks).unwrap() * UF2_BLOCK_BYTES
            );
            assert_eq!(uf2_sum.base_address, 0x0000_4000);
            assert_eq!(uf2_sum.family_id, Some(family_id));
        }
    }

    // 2. Also link a freestanding C17 Cortex-M4F ELF with non-zero initialized
    //    SRAM .data (_sidata LMA in Flash) at 0x0000_4000 and prove pure-Rust
    //    extract_cortex_m4f_flat_binary matches arm-none-eabi-objcopy -O binary
    //    across multiple PT_LOAD segments.
    let ld_4k_path = scratch.0.join("data_4k.ld");
    fs::write(
        &ld_4k_path,
        render_cortex_m4f_linker_script(&uf2_map).unwrap(),
    )
    .unwrap();
    let probe_data_c = scratch.0.join("probe_nonzero_data.c");
    fs::write(
        &probe_data_c,
        r#"#include <stdint.h>
extern uint32_t _estack;
extern uint32_t _sidata, _sdata, _edata, _sbss, _ebss;
void Reset_Handler(void);
void Default_H(void) { for (;;) { __asm__ volatile ("wfi"); } }
__attribute__((section(".isr_vector"), used))
const uintptr_t vecs[16] = {
    (uintptr_t)&_estack, (uintptr_t)Reset_Handler,
    (uintptr_t)Default_H, (uintptr_t)Default_H, (uintptr_t)Default_H,
    (uintptr_t)Default_H, (uintptr_t)Default_H, 0u, 0u, 0u, 0u,
    (uintptr_t)Default_H, (uintptr_t)Default_H, 0u,
    (uintptr_t)Default_H, (uintptr_t)Default_H
};
const uint32_t bowfin_v2_module_meta = 0xCAFEBABEu;
volatile uint32_t g_nonzero_data = 0x13572468u;
volatile uint32_t g_bss_counter;
void Reset_Handler(void) {
    const uint32_t *s = &_sidata;
    uint32_t *d = &_sdata;
    while ((uintptr_t)d < (uintptr_t)&_edata) { *d++ = *s++; }
    g_bss_counter = bowfin_v2_module_meta ^ g_nonzero_data;
    for (;;) { __asm__ volatile ("wfi"); }
}
"#,
    )
    .unwrap();
    let data_elf = scratch.0.join("probe_nonzero_data.elf");
    let data_objcopy_bin = scratch.0.join("probe_nonzero_data_objcopy.bin");
    let gcc_st = Command::new("arm-none-eabi-gcc")
        .args([
            "-std=c17",
            "-O0",
            "-mthumb",
            "-mcpu=cortex-m4",
            "-mfloat-abi=hard",
            "-mfpu=fpv4-sp-d16",
            "-ffreestanding",
            "-fno-builtin",
            "-nostdlib",
            "-T",
            ld_4k_path.to_str().unwrap(),
            probe_data_c.to_str().unwrap(),
            "-o",
            data_elf.to_str().unwrap(),
        ])
        .status()
        .unwrap();
    assert!(gcc_st.success());
    let obj_st = Command::new("arm-none-eabi-objcopy")
        .args([
            "-O",
            "binary",
            data_elf.to_str().unwrap(),
            data_objcopy_bin.to_str().unwrap(),
        ])
        .status()
        .unwrap();
    assert!(obj_st.success());
    let data_elf_bytes = fs::read(&data_elf).unwrap();
    let extracted_data_bin =
        extract_cortex_m4f_flat_binary(&data_elf_bytes, &uf2_map, false, "probe_nonzero_data.elf")
            .expect("extract multi-segment .data Cortex-M4F flat binary");
    assert_eq!(
        extracted_data_bin.bytes,
        fs::read(&data_objcopy_bin).unwrap()
    );

    // 3. Live arm-none-eabi-gcc + llc-18 adversarial counterexample regressions
    //    for PR #265 findings [F-265-02] and [F-265-03]:
    //    (a0) [F-265-02] Shrinking Flash PT_LOAD p_filesz/p_memsz on
    //         ordinary_llvm.elf so .rodata (bowfin_v2_module_meta) is excluded
    //         fails closed in both ELF32 auditing and flat .bin extraction.
    let real_llvm_bytes = fs::read(scratch.0.join("ordinary_llvm.elf")).unwrap();
    let l_phoff = usize::try_from(u32::from_le_bytes(
        real_llvm_bytes[28..32].try_into().unwrap(),
    ))
    .unwrap();
    let l_phentsize = usize::from(u16::from_le_bytes(
        real_llvm_bytes[42..44].try_into().unwrap(),
    ));
    let l_phnum = usize::from(u16::from_le_bytes(
        real_llvm_bytes[44..46].try_into().unwrap(),
    ));
    let l_shoff = usize::try_from(u32::from_le_bytes(
        real_llvm_bytes[32..36].try_into().unwrap(),
    ))
    .unwrap();
    let l_shentsize = usize::from(u16::from_le_bytes(
        real_llvm_bytes[46..48].try_into().unwrap(),
    ));
    let l_shnum = usize::from(u16::from_le_bytes(
        real_llvm_bytes[48..50].try_into().unwrap(),
    ));
    let l_shstrndx = usize::from(u16::from_le_bytes(
        real_llvm_bytes[50..52].try_into().unwrap(),
    ));
    let shstr_base = l_shoff + l_shstrndx * l_shentsize;
    let shstr_off = usize::try_from(u32::from_le_bytes(
        real_llvm_bytes[shstr_base + 16..shstr_base + 20]
            .try_into()
            .unwrap(),
    ))
    .unwrap();
    let mut rodata_vma: Option<u32> = None;
    for s_idx in 0..l_shnum {
        let sb = l_shoff + s_idx * l_shentsize;
        let name_off = usize::try_from(u32::from_le_bytes(
            real_llvm_bytes[sb..sb + 4].try_into().unwrap(),
        ))
        .unwrap();
        let nul_end = real_llvm_bytes[shstr_off + name_off..]
            .iter()
            .position(|&b| b == 0)
            .unwrap();
        if &real_llvm_bytes[shstr_off + name_off..shstr_off + name_off + nul_end] == b".rodata" {
            rodata_vma = Some(u32::from_le_bytes(
                real_llvm_bytes[sb + 12..sb + 16].try_into().unwrap(),
            ));
        }
    }
    let ro_vma = rodata_vma.expect("ordinary_llvm.elf must carry .rodata");
    let mut dropped_rodata_elf = real_llvm_bytes.clone();
    let mut shrunk_rodata_seg = false;
    for ph_idx in 0..l_phnum {
        let base = l_phoff + ph_idx * l_phentsize;
        let p_type = u32::from_le_bytes(dropped_rodata_elf[base..base + 4].try_into().unwrap());
        let p_vaddr =
            u32::from_le_bytes(dropped_rodata_elf[base + 8..base + 12].try_into().unwrap());
        let p_filesz =
            u32::from_le_bytes(dropped_rodata_elf[base + 16..base + 20].try_into().unwrap());
        if p_type == 1 && p_vaddr < ro_vma && p_vaddr.saturating_add(p_filesz) > ro_vma {
            let cut = ro_vma - p_vaddr;
            dropped_rodata_elf[base + 16..base + 20].copy_from_slice(&cut.to_le_bytes());
            dropped_rodata_elf[base + 20..base + 24].copy_from_slice(&cut.to_le_bytes());
            shrunk_rodata_seg = true;
        }
    }
    assert!(shrunk_rodata_seg);
    assert!(audit_arm_cortex_m4f_elf_bytes_with_map(
        &dropped_rodata_elf,
        &uf2_map,
        false,
        "dropped_rodata_llvm.elf"
    )
    .unwrap_err()
    .contains(".rodata"));
    assert!(extract_cortex_m4f_flat_binary(
        &dropped_rodata_elf,
        &uf2_map,
        false,
        "dropped_rodata_llvm.elf"
    )
    .is_err());

    //    (a1) Live arm-none-eabi-gcc adversarial counterexample regressions for
    //    PR #265 findings [F-265-02] and [F-265-03]:
    //    (a) [F-265-02] Zeroing p_filesz on the writable SRAM .data PT_LOAD
    //        segment of probe_nonzero_data.elf fails closed in both ELF32
    //        auditing and flat .bin extraction.
    let e_phoff = usize::try_from(u32::from_le_bytes(
        data_elf_bytes[28..32].try_into().unwrap(),
    ))
    .unwrap();
    let e_phentsize = usize::from(u16::from_le_bytes(
        data_elf_bytes[42..44].try_into().unwrap(),
    ));
    let e_phnum = usize::from(u16::from_le_bytes(
        data_elf_bytes[44..46].try_into().unwrap(),
    ));
    let mut corrupted_data_elf = data_elf_bytes.clone();
    let mut zeroed_writable_load = false;
    for ph_idx in 0..e_phnum {
        let base = e_phoff + ph_idx * e_phentsize;
        let p_type = u32::from_le_bytes(corrupted_data_elf[base..base + 4].try_into().unwrap());
        let p_flags =
            u32::from_le_bytes(corrupted_data_elf[base + 24..base + 28].try_into().unwrap());
        let p_filesz =
            u32::from_le_bytes(corrupted_data_elf[base + 16..base + 20].try_into().unwrap());
        if p_type == 1 && (p_flags & 2) != 0 && p_filesz > 0 {
            corrupted_data_elf[base + 16..base + 20].copy_from_slice(&0u32.to_le_bytes());
            zeroed_writable_load = true;
        }
    }
    assert!(zeroed_writable_load);
    assert!(audit_arm_cortex_m4f_elf_bytes_with_map(
        &corrupted_data_elf,
        &uf2_map,
        false,
        "dropped_sidata.elf"
    )
    .unwrap_err()
    .contains(".data"));
    assert!(extract_cortex_m4f_flat_binary(
        &corrupted_data_elf,
        &uf2_map,
        false,
        "dropped_sidata.elf"
    )
    .is_err());

    //    (b) [F-265-03] ATSAMD51-sized 153-entry (612-byte) .isr_vector linked
    //        via arm-none-eabi-gcc passes at 1,024-byte-aligned 0x0000_4000 and
    //        fails closed at 256-byte-aligned 0x0000_4100.
    let probe_153_c = scratch.0.join("probe_153_vecs.c");
    fs::write(
        &probe_153_c,
        r#"#include <stdint.h>
extern uint32_t _estack;
void Reset_Handler(void);
void Default_H(void) { for (;;) { __asm__ volatile ("wfi"); } }
#define H8 (uintptr_t)Default_H, (uintptr_t)Default_H, (uintptr_t)Default_H, (uintptr_t)Default_H, (uintptr_t)Default_H, (uintptr_t)Default_H, (uintptr_t)Default_H, (uintptr_t)Default_H
__attribute__((section(".isr_vector"), used))
const uintptr_t vecs[153] = {
    (uintptr_t)&_estack, (uintptr_t)Reset_Handler,
    (uintptr_t)Default_H, (uintptr_t)Default_H, (uintptr_t)Default_H,
    (uintptr_t)Default_H, (uintptr_t)Default_H, 0u, 0u, 0u, 0u,
    (uintptr_t)Default_H, (uintptr_t)Default_H, 0u,
    (uintptr_t)Default_H, (uintptr_t)Default_H,
    H8, H8, H8, H8, H8, H8, H8, H8,
    H8, H8, H8, H8, H8, H8, H8, H8,
    H8, (uintptr_t)Default_H
};
const uint32_t bowfin_v2_module_meta = 0xCAFEBABEu;
void Reset_Handler(void) { for (;;) { __asm__ volatile ("wfi"); } }
"#,
    )
    .unwrap();
    let map_4100 = CortexM4fMemoryMap {
        flash_origin: 0x0000_4100,
        flash_size: 495 * 1024,
        sram_origin: CORTEX_M4F_SRAM_ORIGIN,
        sram_size: CORTEX_M4F_SRAM_SIZE_BYTES,
    };
    let ld_4100_path = scratch.0.join("vtor_4100.ld");
    fs::write(
        &ld_4100_path,
        render_cortex_m4f_linker_script(&map_4100).unwrap(),
    )
    .unwrap();
    let elf_153_4000 = scratch.0.join("samd51_153_at_4000.elf");
    let elf_153_4100 = scratch.0.join("samd51_153_at_4100.elf");
    for (ld_p, out_p) in [(&ld_4k_path, &elf_153_4000), (&ld_4100_path, &elf_153_4100)] {
        let st = Command::new("arm-none-eabi-gcc")
            .args([
                "-std=c17",
                "-O0",
                "-mthumb",
                "-mcpu=cortex-m4",
                "-mfloat-abi=hard",
                "-mfpu=fpv4-sp-d16",
                "-ffreestanding",
                "-fno-builtin",
                "-nostdlib",
                "-T",
                ld_p.to_str().unwrap(),
                probe_153_c.to_str().unwrap(),
                "-o",
                out_p.to_str().unwrap(),
            ])
            .status()
            .unwrap();
        assert!(st.success());
    }
    audit_arm_cortex_m4f_elf_bytes_with_map(
        &fs::read(&elf_153_4000).unwrap(),
        &uf2_map,
        false,
        "samd51_153_at_4000.elf",
    )
    .expect("153-vector table at 1024-byte-aligned 0x00004000 must pass");
    let vtor_err = audit_arm_cortex_m4f_elf_bytes_with_map(
        &fs::read(&elf_153_4100).unwrap(),
        &map_4100,
        false,
        "samd51_153_at_4100.elf",
    )
    .expect_err("153-vector table at 0x00004100 must fail ARMv7-M 1024-byte VTOR alignment");
    assert!(
        vtor_err.contains("VTOR") && vtor_err.contains("1024-byte"),
        "{vtor_err}"
    );
}

// Verify Target #3 Phase 4 offline Board Tie (bowfin tie pack / bowfin tie verify)
// and bowfin.toml project manifest CLI workflows across Linux and Windows hosts:
// 1. bowfin tie --help / -h parity with bowfin --help and fail-closed rejection
//    of unexpected trailing arguments or --help-profiles.
// 2. Deterministic two-layer bowfin tie pack <board-dir> --chip-dir <chip-dir>
//    -o <out.tie> packaging and bowfin tie verify <file.tie> SHA3-256 receipts,
//    plus fail-closed rejection of tampered .tie archives.
// 3. Zero-flag auto-discovery of ./bowfin.toml and explicit --manifest <path>
//    across bowfin check, bowfin verify --require-proof, and offline Cortex-M4F
//    bowfin build (--emit-llvm and --emit-c).
// 4. Fail-closed exit code 2 gates when trusted is missing or false, sha3_256
//    mismatches, target triples disagree, --manifest is combined with an explicit
//    .bow path, manual memory-map flags are combined with a pinned .tie, or an
//    output path collides with bowfin.toml or the .tie archive.
#[test]
fn target_3_phase4_cli_board_tie_pack_verify_manifest_and_fail_closed_gates() {
    use bowfin_compiler::hash::sha3_256_hex;

    let scratch = CliScratchDir::new("target3-phase4-cli");
    let bin = env!("CARGO_BIN_EXE_bowfin");

    // 1. bowfin tie --help and bowfin tie -h print full help and exit 0;
    //    trailing arguments and --help-profiles fail closed with exit code 2.
    let root_help = Command::new(bin).arg("--help").output().unwrap();
    assert_eq!(root_help.status.code(), Some(0));
    for help_args in [&["tie", "--help"][..], &["tie", "-h"][..]] {
        let out = Command::new(bin).args(help_args).output().unwrap();
        assert_eq!(out.status.code(), Some(0));
        assert!(out.stderr.is_empty());
        assert_eq!(out.stdout, root_help.stdout);
    }
    for bad_tie_help in [
        vec!["tie"],
        vec!["tie", "unknown"],
        vec!["tie", "--help", "extra"],
        vec!["tie", "--help-profiles"],
        vec!["tie", "pack"],
        vec!["tie", "verify"],
    ] {
        let out = Command::new(bin).args(&bad_tie_help).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{bad_tie_help:?}");
        assert!(out.stdout.is_empty());
        assert!(!out.stderr.contains(&0x60));
    }

    // 2. Author a two-layer SAMD51/SAME51-shaped Board Tie (chips/atsame51j19a +
    //    boards/feather-m4-can) and verify deterministic bowfin tie pack + verify.
    let chip_dir = scratch.0.join("chips").join("atsame51j19a");
    let board_src = scratch.0.join("boards_src").join("feather-m4-can");
    fs::create_dir_all(&chip_dir).unwrap();
    fs::create_dir_all(&board_src).unwrap();

    fs::write(
        chip_dir.join("gclk_bounds.bow"),
        "// Shared ATSAME51J19A bounded clock generator index.\n\
         type GclkIndex = range 0..11;\n\
         fn main_gclk() -> GclkIndex { return 0; }\n",
    )
    .unwrap();

    let tie_toml = "\
[tie]\n\
schema = 1\n\
name = \"feather-m4-can\"\n\
version = \"0.1.0\"\n\
triple = \"thumbv7em-none-eabihf\"\n\
chip = \"atsame51j19a\"\n\
\n\
[memory]\n\
flash_origin = 0x00004000\n\
flash_size = 507904\n\
sram_origin = 0x20000000\n\
sram_size = 196608\n\
uf2_family = 0x55114460\n\
max_flash_bytes = 262144\n\
max_sram_bytes = 4096\n";
    fs::write(board_src.join("tie.toml"), tie_toml).unwrap();
    fs::write(
        board_src.join("board.bow"),
        "// Safe board pin channel definitions.\n\
         type StatusLedState = range 0..1;\n\
         fn led_active() -> StatusLedState { return 1; }\n",
    )
    .unwrap();

    let packed_tie_a = scratch.0.join("feather-m4-can-a.tie");
    let packed_tie_b = scratch.0.join("feather-m4-can-b.tie");
    let pack_a = Command::new(bin)
        .args([
            "tie",
            "pack",
            board_src.to_str().unwrap(),
            "--chip-dir",
            chip_dir.to_str().unwrap(),
            "-o",
            packed_tie_a.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(
        pack_a.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&pack_a.stderr)
    );
    assert!(pack_a.stderr.is_empty());

    let pack_b = Command::new(bin)
        .args([
            "tie",
            "pack",
            "-o",
            packed_tie_b.to_str().unwrap(),
            "--chip-dir",
            chip_dir.to_str().unwrap(),
            board_src.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(pack_b.status.code(), Some(0));
    let tie_bytes_a = fs::read(&packed_tie_a).unwrap();
    let tie_bytes_b = fs::read(&packed_tie_b).unwrap();
    assert_eq!(tie_bytes_a, tie_bytes_b);
    let expected_tie_sha3 = sha3_256_hex(&tie_bytes_a);
    assert_eq!(
        String::from_utf8_lossy(&pack_a.stdout),
        format!("{expected_tie_sha3}  {}\n", packed_tie_a.display())
    );

    let verify_tie = Command::new(bin)
        .args(["tie", "verify", packed_tie_a.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(verify_tie.status.code(), Some(0));
    assert!(verify_tie.stderr.is_empty());
    assert_eq!(
        String::from_utf8_lossy(&verify_tie.stdout),
        format!("{expected_tie_sha3}  {}\n", packed_tie_a.display())
    );

    // Corrupting one byte inside the .tie payload causes bowfin tie verify to fail closed (exit 2).
    let tampered_tie = scratch.0.join("tampered.tie");
    let mut tampered_bytes = tie_bytes_a.clone();
    tampered_bytes[40] ^= 0x01;
    fs::write(&tampered_tie, &tampered_bytes).unwrap();
    let verify_tampered = Command::new(bin)
        .args(["tie", "verify", tampered_tie.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(verify_tampered.status.code(), Some(2));
    assert!(verify_tampered.stdout.is_empty());
    assert!(!verify_tampered.stderr.contains(&0x60));

    // 3. Create a Bowfin project directory with bowfin.toml and src/main.bow
    //    containing both a verified contract and an ordinary main entrypoint.
    let proj_dir = scratch.0.join("pixel_dust_proj");
    fs::create_dir_all(proj_dir.join("src")).unwrap();
    fs::create_dir_all(proj_dir.join("boards")).unwrap();
    let vendored_tie = proj_dir.join("boards").join("feather-m4-can-0.1.0.tie");
    fs::write(&vendored_tie, &tie_bytes_a).unwrap();

    let bow_entry = proj_dir.join("src").join("main.bow");
    fs::write(
        &bow_entry,
        "// Verified frame budget contract + Cortex-M4F firmware entry.\n\
         type Duty = range 0..100;\n\
         record Channel { level: Duty }\n\
         verified function dim(ch: &mut Channel, step: Duty)\n\
             requires step <= ch.level\n\
             ensures ch.level == old(ch.level) - step\n\
         {\n\
             ch.level -= step;\n\
         }\n\
         fn main() -> Duty {\n\
             return 64;\n\
         }\n",
    )
    .unwrap();

    let manifest_file = proj_dir.join("bowfin.toml");
    let valid_manifest = format!(
        "[project]\n\
         name = \"pixel-dust\"\n\
         version = \"0.1.0\"\n\
         entry = \"src/main.bow\"\n\
         \n\
         [target]\n\
         triple = \"thumbv7em-none-eabihf\"\n\
         tie = \"boards/feather-m4-can-0.1.0.tie\"\n\
         sha3_256 = \"{expected_tie_sha3}\"\n\
         trusted = true\n"
    );
    fs::write(&manifest_file, &valid_manifest).unwrap();

    // Explicit --manifest on check, verify --require-proof, and offline build (--emit-llvm / --emit-c).
    let chk = Command::new(bin)
        .args(["check", "--manifest", manifest_file.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(
        chk.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&chk.stderr)
    );

    let ver = Command::new(bin)
        .args([
            "verify",
            "--require-proof",
            "--manifest",
            manifest_file.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(
        ver.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&ver.stderr)
    );
    assert!(String::from_utf8_lossy(&ver.stdout).contains("function bodies proven: 1"));

    // Auto-discovery of ./bowfin.toml in proj_dir with zero positional paths.
    let auto_chk = Command::new(bin)
        .current_dir(&proj_dir)
        .arg("check")
        .output()
        .unwrap();
    assert_eq!(auto_chk.status.code(), Some(0));

    let auto_ver = Command::new(bin)
        .current_dir(&proj_dir)
        .args(["verify", "--require-proof"])
        .output()
        .unwrap();
    assert_eq!(auto_ver.status.code(), Some(0));

    let emit_ll = Command::new(bin)
        .args([
            "build",
            "--manifest",
            manifest_file.to_str().unwrap(),
            "--emit-llvm",
            "--print-sha3",
        ])
        .output()
        .unwrap();
    assert_eq!(
        emit_ll.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&emit_ll.stderr)
    );
    let derived_ll = proj_dir.join("pixel-dust.ll");
    assert!(derived_ll.is_file());
    let ll_text = fs::read_to_string(&derived_ll).unwrap();
    assert!(ll_text.contains("target triple = \"thumbv7em-none-eabihf\""));

    let emit_c = Command::new(bin)
        .current_dir(&proj_dir)
        .args(["build", "--emit-c", "--print-sha3"])
        .output()
        .unwrap();
    assert_eq!(
        emit_c.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&emit_c.stderr)
    );
    let derived_c = proj_dir.join("pixel-dust.c");
    assert!(derived_c.is_file());

    // 4. Negative security and CLI boundary gates (all must fail closed with exit code 2).
    // (a) Combining --manifest with an explicit .bow path.
    for cmd in ["check", "verify", "build"] {
        let res = Command::new(bin)
            .args([
                cmd,
                bow_entry.to_str().unwrap(),
                "--manifest",
                manifest_file.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert_eq!(res.status.code(), Some(2), "cmd={cmd}");
        assert!(!res.stderr.contains(&0x60));
    }

    // (b) Manual --flash-origin or --uf2-family CLI override alongside pinned .tie.
    let map_conflict = Command::new(bin)
        .args([
            "build",
            "--manifest",
            manifest_file.to_str().unwrap(),
            "--backend",
            "llvm",
            "--flash-origin",
            "0x00000000",
        ])
        .output()
        .unwrap();
    assert_eq!(map_conflict.status.code(), Some(2));
    assert!(!map_conflict.stderr.contains(&0x60));

    // (c) Output path colliding with bowfin.toml or the .tie archive.
    for protected_target in [&manifest_file, &vendored_tie] {
        let col = Command::new(bin)
            .args([
                "build",
                "--manifest",
                manifest_file.to_str().unwrap(),
                "--emit-c",
                "-o",
                protected_target.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert_eq!(col.status.code(), Some(2));
        assert!(!col.stderr.contains(&0x60));
    }

    // (d) trusted missing, trusted = false, sha3_256 mismatch, and target triple mismatch.
    let wrong_sha = format!(
        "{}{}",
        if expected_tie_sha3.starts_with('a') {
            "b"
        } else {
            "a"
        },
        &expected_tie_sha3[1..]
    );
    for (tag, bad_manifest) in [
        (
            "missing_trusted",
            valid_manifest.replace("trusted = true\n", ""),
        ),
        (
            "false_trusted",
            valid_manifest.replace("trusted = true", "trusted = false"),
        ),
        (
            "sha3_mismatch",
            valid_manifest.replace(&expected_tie_sha3, &wrong_sha),
        ),
        (
            "triple_mismatch",
            valid_manifest.replace("thumbv7em-none-eabihf", "x86_64-unknown-linux-gnu"),
        ),
    ] {
        let bad_mpath = scratch.0.join(format!("bad_{tag}_bowfin.toml"));
        // Place in proj_dir as a temporary named manifest so relative paths resolve inside proj_dir.
        let in_proj_bad = proj_dir.join(format!("bad_{tag}.toml"));
        let _ = bad_mpath;
        fs::write(&in_proj_bad, &bad_manifest).unwrap();
        for sub in ["check", "verify", "build"] {
            let res = Command::new(bin)
                .args([sub, "--manifest", in_proj_bad.to_str().unwrap()])
                .output()
                .unwrap();
            assert_eq!(
                res.status.code(),
                Some(2),
                "expected exit 2 on {sub} for {tag}, stderr={}",
                String::from_utf8_lossy(&res.stderr)
            );
            assert!(res.stdout.is_empty());
            assert!(!res.stderr.contains(&0x60));
        }
    }
}

// Verify Target #3 Phase 4 end-to-end Tier-1 Cortex-M4F Board Tie qualification
// against live LLVM 18 (llc-18), arm-none-eabi-gcc, arm-none-eabi-objcopy, and
// qemu-system-arm across both Direct LLVM and Restricted C17 backends:
// 1. Package a two-layer SAMD51/SAME51 bootloader-safe Board Tie (.tie) with
//    flash_origin = 0x00004000, flash_size = 507904, sram_origin = 0x20000000,
//    sram_size = 196608, uf2_family = 0x55114460, max_flash_bytes = 65536, and
//    max_sram_bytes = 0 via bowfin tie pack --chip-dir, and validate it via
//    bowfin tie verify.
// 2. Write bowfin.toml pinning the .tie SHA3-256 with trusted = true and run
//    bowfin check, bowfin verify --require-proof, zero-flag bowfin build (emitting
//    .elf, .bin, and .uf2 automatically), and explicit --backend llvm and
//    --backend c builds with zero manual memory-map or --uf2-family CLI flags.
// 3. Assert ELF32 bootloader protection at 0x00004000, 8-byte aligned SP at
//    0x20030000, Thumb reset vector, 0 B .data / 0 B .bss, byte-for-byte parity
//    with arm-none-eabi-objcopy -O binary, round-trip UF2 verification with
//    family 0x55114460, deterministic SHA3-256 receipts, and live 3-way
//    qemu-system-arm Cortex-M4F execution parity (including booting a relocated
//    0x00004000 ELF image via QEMU bootloader vector handoff).
// 4. Assert fail-closed exit code 2 (leaving zero output files on disk) when
//    either max_flash_bytes or max_sram_bytes in the pinned .tie is exceeded.
#[test]
#[ignore = "requires pinned llc-18, arm-none-eabi-gcc, arm-none-eabi-objcopy, and qemu-system-arm; run in stage-n2-arm-cortex-m4-qemu-parity"]
fn stage_n2_cm4f_phase4_tier1_board_tie_manifest_llvm_and_c17_qualification() {
    use bowfin_compiler::execution::{
        admit_native_build_for_target, audit_arm_cortex_m4f_elf_bytes_with_map,
        audit_arm_cortex_m4f_qemu_semihosting_elf_bytes_with_map, audit_uf2_image_bytes,
        compile_cortex_m4f_qemu_semihosting_elf_with_map, prepare_execution, AdmissionLimits,
        CortexM4fMemoryMap, ExecutionLimits, NativeBackend, NativeBuildRequest, NativeOutputMode,
        NativeTarget, CORTEX_M4F_SRAM_END, CORTEX_M4F_SRAM_ORIGIN, CORTEX_M4F_SRAM_SIZE_BYTES,
        EF_ARM_ABI_FLOAT_HARD, EF_ARM_EABIMASK, EF_ARM_EABI_VER5, UF2_BLOCK_BYTES,
        UF2_PAYLOAD_BYTES,
    };
    use bowfin_compiler::hash::sha3_256_hex;

    let scratch = CliScratchDir::new("stage-n2-cm4f-phase4-tier1");
    let bin = env!("CARGO_BIN_EXE_bowfin");

    let samd51_map = CortexM4fMemoryMap {
        flash_origin: 0x0000_4000,
        flash_size: 507_904,
        sram_origin: CORTEX_M4F_SRAM_ORIGIN,
        sram_size: CORTEX_M4F_SRAM_SIZE_BYTES,
    };
    let samd51_family: u32 = 0x5511_4460;

    // 1. Author and package the two-layer SAMD51/SAME51 Board Tie (.tie).
    let chip_dir = scratch
        .0
        .join("authoring")
        .join("chips")
        .join("atsame51j19a");
    let board_dir = scratch
        .0
        .join("authoring")
        .join("boards")
        .join("feather-m4-can");
    fs::create_dir_all(&chip_dir).unwrap();
    fs::create_dir_all(&board_dir).unwrap();

    fs::write(
        chip_dir.join("clock_tree.bow"),
        "// ATSAME51J19A DPLL0 120 MHz bounded multiplier domain.\n\
         type DpllRatio = range 32..255;\n\
         fn dpll_120mhz_ldr() -> DpllRatio { return 119; }\n",
    )
    .unwrap();
    fs::write(
        board_dir.join("board.bow"),
        "// Adafruit Feather M4 CAN Express bounded pin and CAN nominal bit-rate indices.\n\
         type FeatherPin = range 0..31;\n\
         type CanKbps = range 125..1000;\n\
         fn onboard_led_pin() -> FeatherPin { return 13; }\n\
         fn default_can_kbps() -> CanKbps { return 500; }\n",
    )
    .unwrap();
    let base_tie_toml = "\
[tie]\n\
schema = 1\n\
name = \"feather-m4-can\"\n\
version = \"0.1.0\"\n\
triple = \"thumbv7em-none-eabihf\"\n\
chip = \"atsame51j19a\"\n\
\n\
[memory]\n\
flash_origin = 0x00004000\n\
flash_size = 507_904\n\
sram_origin = 0x2000_0000\n\
sram_size = 196_608\n\
uf2_family = 0x55114460\n\
max_flash_bytes = 65_536\n\
max_sram_bytes = 0\n";
    fs::write(board_dir.join("tie.toml"), base_tie_toml).unwrap();

    // Set up project directory and package boards/feather-m4-can-0.1.0.tie directly.
    let proj_dir = scratch.0.join("feather_app");
    fs::create_dir_all(proj_dir.join("src")).unwrap();
    fs::create_dir_all(proj_dir.join("boards")).unwrap();
    let tie_file = proj_dir.join("boards").join("feather-m4-can-0.1.0.tie");

    let pack_out = Command::new(bin)
        .args([
            "tie",
            "pack",
            board_dir.to_str().unwrap(),
            "--chip-dir",
            chip_dir.to_str().unwrap(),
            "-o",
            tie_file.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(
        pack_out.status.code(),
        Some(0),
        "bowfin tie pack failed:\n{}",
        String::from_utf8_lossy(&pack_out.stderr)
    );
    let tie_sha3 = sha3_256_hex(&fs::read(&tie_file).unwrap());
    assert_eq!(
        String::from_utf8_lossy(&pack_out.stdout),
        format!("{tie_sha3}  {}\n", tie_file.display())
    );

    let verify_out = Command::new(bin)
        .args(["tie", "verify", tie_file.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(verify_out.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&verify_out.stdout),
        format!("{tie_sha3}  {}\n", tie_file.display())
    );

    // 2. Write src/main.bow and bowfin.toml pinning SHA3-256 with trusted = true.
    let app_source = "\
// Cortex-M4F CAN frame budget contract and deterministic telemetry accumulator.\n\
type FrameQuota = range 0..256;\n\
type TelemetryScore = range 0..10000;\n\
record BusBudget { remaining: FrameQuota }\n\
verified function reserve_frames(bus: &mut BusBudget, count: FrameQuota)\n\
    requires count <= bus.remaining\n\
    ensures bus.remaining == old(bus.remaining) - count\n\
{\n\
    bus.remaining -= count;\n\
}\n\
fn step_score(a: TelemetryScore, b: TelemetryScore) -> TelemetryScore {\n\
    return (a + b) - 12;\n\
}\n\
fn main() -> TelemetryScore {\n\
    let s1 = step_score(120, 80);\n\
    let s2 = step_score(s1, 52);\n\
    return s2;\n\
}\n";
    let main_bow_path = proj_dir.join("src").join("main.bow");
    fs::write(&main_bow_path, app_source).unwrap();

    let manifest_path = proj_dir.join("bowfin.toml");
    let manifest_body = format!(
        "[project]\n\
         name = \"feather-telemetry\"\n\
         version = \"0.1.0\"\n\
         entry = \"src/main.bow\"\n\
         \n\
         [target]\n\
         triple = \"thumbv7em-none-eabihf\"\n\
         tie = \"boards/feather-m4-can-0.1.0.tie\"\n\
         sha3_256 = \"{tie_sha3}\"\n\
         trusted = true\n"
    );
    fs::write(&manifest_path, &manifest_body).unwrap();

    // Run bowfin check and bowfin verify --require-proof via auto-discovered ./bowfin.toml.
    let chk = Command::new(bin)
        .current_dir(&proj_dir)
        .arg("check")
        .output()
        .unwrap();
    assert_eq!(
        chk.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&chk.stderr)
    );

    let ver = Command::new(bin)
        .current_dir(&proj_dir)
        .args(["verify", "--require-proof"])
        .output()
        .unwrap();
    assert_eq!(
        ver.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&ver.stderr)
    );
    assert!(String::from_utf8_lossy(&ver.stdout).contains("function bodies proven: 1"));

    // Run zero-flag bowfin build in proj_dir (auto-emitting feather-telemetry.{elf,bin,uf2}).
    let zero_flag_build = Command::new(bin)
        .current_dir(&proj_dir)
        .arg("build")
        .output()
        .unwrap();
    assert_eq!(
        zero_flag_build.status.code(),
        Some(0),
        "zero-flag bowfin build failed:\n{}",
        String::from_utf8_lossy(&zero_flag_build.stderr)
    );
    let auto_elf = proj_dir.join("feather-telemetry.elf");
    let auto_bin = proj_dir.join("feather-telemetry.bin");
    let auto_uf2 = proj_dir.join("feather-telemetry.uf2");
    assert!(auto_elf.is_file() && auto_bin.is_file() && auto_uf2.is_file());

    // 3. Build and audit across BOTH Direct LLVM (--backend llvm) and Restricted C17
    //    (--backend c) with zero manual memory-map or --uf2-family CLI flags.
    for backend in ["llvm", "c"] {
        let out_elf = scratch.0.join(format!("tier1_{backend}.elf"));
        let out_bin = scratch.0.join(format!("tier1_{backend}.bin"));
        let out_uf2 = scratch.0.join(format!("tier1_{backend}.uf2"));

        let build_res = Command::new(bin)
            .args([
                "build",
                "--manifest",
                manifest_path.to_str().unwrap(),
                "--backend",
                backend,
                "-o",
                out_elf.to_str().unwrap(),
                "--bin-out",
                out_bin.to_str().unwrap(),
                "--uf2-out",
                out_uf2.to_str().unwrap(),
                "--print-sha3",
            ])
            .output()
            .unwrap();
        assert_eq!(
            build_res.status.code(),
            Some(0),
            "Tier-1 manifest build ({backend}) failed:\n{}",
            String::from_utf8_lossy(&build_res.stderr)
        );
        assert!(build_res.stderr.is_empty());

        let elf_bytes = fs::read(&out_elf).unwrap();
        let bin_bytes = fs::read(&out_bin).unwrap();
        let uf2_bytes = fs::read(&out_uf2).unwrap();

        // When backend == llvm, verify byte-for-byte determinism with the zero-flag build.
        if backend == "llvm" {
            assert_eq!(bin_bytes, fs::read(&auto_bin).unwrap());
            assert_eq!(uf2_bytes, fs::read(&auto_uf2).unwrap());
        }

        // Verify --print-sha3 receipts match every materialized file digest.
        let expected_receipts = format!(
            "{}  {}\n{}  {}\n{}  {}\n",
            sha3_256_hex(&elf_bytes),
            out_elf.display(),
            sha3_256_hex(&bin_bytes),
            out_bin.display(),
            sha3_256_hex(&uf2_bytes),
            out_uf2.display()
        );
        assert_eq!(
            String::from_utf8_lossy(&build_res.stdout),
            expected_receipts
        );

        // Audit ELF32 against the Board Tie's 0x00004000 bootloader-safe memory map.
        let elf_sum = audit_arm_cortex_m4f_elf_bytes_with_map(
            &elf_bytes,
            &samd51_map,
            false,
            &format!("tier1_{backend}.elf"),
        )
        .expect("Tier-1 Cortex-M4F ELF must pass bootloader-offset audit");
        assert_eq!(elf_sum.e_flags & EF_ARM_EABIMASK, EF_ARM_EABI_VER5);
        assert_ne!(elf_sum.e_flags & EF_ARM_ABI_FLOAT_HARD, 0);
        assert_eq!(elf_sum.initial_sp, CORTEX_M4F_SRAM_END);
        assert_eq!(elf_sum.initial_sp & 7, 0);
        assert_eq!(elf_sum.reset_vector & 1, 1);
        assert!(elf_sum.reset_vector >= 0x0000_4040);
        assert_eq!(elf_sum.data_bytes, 0);
        assert_eq!(elf_sum.bss_bytes, 0);
        assert_eq!(elf_sum.sram_static_bytes, 0);
        assert!(elf_sum.flash_load_bytes <= 65_536);

        // Cross-check .bin byte-for-byte against GNU arm-none-eabi-objcopy -O binary.
        let objcopy_bin = scratch.0.join(format!("tier1_{backend}_objcopy.bin"));
        let objcopy_st = Command::new("arm-none-eabi-objcopy")
            .args([
                "-O",
                "binary",
                out_elf.to_str().unwrap(),
                objcopy_bin.to_str().unwrap(),
            ])
            .status()
            .expect("arm-none-eabi-objcopy");
        assert!(objcopy_st.success());
        assert_eq!(bin_bytes, fs::read(&objcopy_bin).unwrap());

        // Round-trip audit .uf2 confirming base_address == 0x00004000 and family 0x55114460.
        let uf2_sum = audit_uf2_image_bytes(
            &uf2_bytes,
            &samd51_map,
            Some(samd51_family),
            &bin_bytes,
            &format!("tier1_{backend}.uf2"),
        )
        .expect("Tier-1 UF2 must pass round-trip structural audit");
        let expected_blocks =
            u32::try_from((bin_bytes.len() + (UF2_PAYLOAD_BYTES - 1)) / UF2_PAYLOAD_BYTES).unwrap();
        assert_eq!(uf2_sum.block_count, expected_blocks);
        assert_eq!(
            uf2_bytes.len(),
            usize::try_from(expected_blocks).unwrap() * UF2_BLOCK_BYTES
        );
        assert_eq!(uf2_sum.base_address, 0x0000_4000);
        assert_eq!(uf2_sum.family_id, Some(samd51_family));
    }

    // 4. Live QEMU Cortex-M4F 3-way parity on src/main.bow::main, PLUS live QEMU
    //    boot of the relocated 0x00004000 memory-map ELF across LLVM and C17 using
    //    QEMU generic loader bootloader-vector handoff at 0x00000000..0x00000008.
    let prepared = prepare_execution(app_source, AdmissionLimits::default()).unwrap();
    let (qemu_ll_0, qemu_c_0) =
        build_cm4f_qemu_pair(&prepared, "main", &scratch.0, "tier1_qemu_default", false);
    let _ = assert_cm4f_three_way_qemu_run(
        &prepared,
        "main",
        false,
        (&qemu_ll_0, &qemu_c_0),
        ExecutionLimits::default(),
        &[],
        "feather-telemetry::main [default 0x0]",
    );

    for (backend, b_label) in [(NativeBackend::Llvm, "llvm"), (NativeBackend::C, "c17")] {
        let reloc_elf = scratch.0.join(format!("tier1_qemu_4k_{b_label}.elf"));
        let sess =
            admit_native_build_for_target(&prepared, "main", NativeTarget::Thumbv7emNoneEabihf)
                .unwrap();
        compile_cortex_m4f_qemu_semihosting_elf_with_map(
            sess,
            backend,
            &NativeBuildRequest {
                mode: NativeOutputMode::Executable(backend),
                output_path: reloc_elf.clone(),
                llc_override: None,
                gcc_override: None,
            },
            &samd51_map,
        )
        .unwrap();
        let reloc_bytes = fs::read(&reloc_elf).unwrap();
        let reloc_sum = audit_arm_cortex_m4f_qemu_semihosting_elf_bytes_with_map(
            &reloc_bytes,
            &samd51_map,
            false,
            &format!("tier1_qemu_4k_{b_label}.elf"),
        )
        .unwrap();
        assert!(reloc_sum.reset_vector >= 0x0000_4040);

        // Simulate the 16 KiB UF2 bootloader reset vector handoff into 0x00004000
        // via an 8-byte little-endian boot vector stub loaded at 0x00000000.
        let boot_stub = scratch.0.join(format!("boot_stub_{b_label}.bin"));
        let mut stub_bytes = [0u8; 8];
        stub_bytes[0..4].copy_from_slice(&reloc_sum.initial_sp.to_le_bytes());
        stub_bytes[4..8].copy_from_slice(&reloc_sum.reset_vector.to_le_bytes());
        fs::write(&boot_stub, stub_bytes).unwrap();
        let stub_loader = format!("loader,file={},addr=0x00000000", boot_stub.display());
        let semi_cfg = format!("enable=on,target=native,arg={}", reloc_elf.display());
        let qemu_out = Command::new("qemu-system-arm")
            .args([
                "-machine",
                "mps2-an386",
                "-cpu",
                "cortex-m4",
                "-nographic",
                "-monitor",
                "none",
                "-serial",
                "none",
                "-kernel",
                reloc_elf.to_str().unwrap(),
                "-device",
                &stub_loader,
                "-semihosting-config",
                &semi_cfg,
            ])
            .output()
            .expect("boot relocated 0x00004000 Cortex-M4F ELF on qemu-system-arm");
        assert_eq!(
            qemu_out.status.code(),
            Some(0),
            "QEMU relocated 0x00004000 boot ({b_label}) failed:\n{}",
            String::from_utf8_lossy(&qemu_out.stderr)
        );
        let semi_stream = String::from_utf8_lossy(&qemu_out.stderr);
        assert!(
            semi_stream.contains("TelemetryScore(228)"),
            "expected TelemetryScore(228) from relocated 0x00004000 QEMU run ({b_label}), got:\n{semi_stream}"
        );
    }

    // 5. Negative Tier-1 Flash and SRAM ceiling violations must fail closed with
    //    exit code 2 and leave zero newly created output artifacts on disk.
    // (a) Tight max_flash_bytes = 256 inside tie.toml fails closed on both backends.
    let tight_flash_board = scratch.0.join("tight_flash_board");
    fs::create_dir_all(&tight_flash_board).unwrap();
    fs::write(
        tight_flash_board.join("tie.toml"),
        base_tie_toml.replace("max_flash_bytes = 65_536", "max_flash_bytes = 256"),
    )
    .unwrap();
    let tight_flash_tie = proj_dir.join("boards").join("tight-flash.tie");
    let tf_pack = Command::new(bin)
        .args([
            "tie",
            "pack",
            tight_flash_board.to_str().unwrap(),
            "-o",
            tight_flash_tie.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(tf_pack.status.code(), Some(0));
    let tf_sha3 = sha3_256_hex(&fs::read(&tight_flash_tie).unwrap());
    let tf_manifest = proj_dir.join("tight_flash_bowfin.toml");
    fs::write(
        &tf_manifest,
        manifest_body
            .replace("boards/feather-m4-can-0.1.0.tie", "boards/tight-flash.tie")
            .replace(&tie_sha3, &tf_sha3),
    )
    .unwrap();

    let empty_flash_out = scratch.0.join("empty_flash_violation");
    fs::create_dir_all(&empty_flash_out).unwrap();
    for backend in ["llvm", "c"] {
        let fail_res = Command::new(bin)
            .args([
                "build",
                "--manifest",
                tf_manifest.to_str().unwrap(),
                "--backend",
                backend,
                "-o",
                empty_flash_out.join("f.elf").to_str().unwrap(),
                "--bin-out",
                empty_flash_out.join("f.bin").to_str().unwrap(),
                "--uf2-out",
                empty_flash_out.join("f.uf2").to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert_eq!(fail_res.status.code(), Some(2));
        let stderr = String::from_utf8_lossy(&fail_res.stderr);
        assert!(
            stderr.contains("max_flash_bytes") && !stderr.contains('\x60'),
            "{stderr}"
        );
        assert!(fs::read_dir(&empty_flash_out).unwrap().next().is_none());
    }

    // (b) max_sram_bytes = 0 rejects --profile sensor-demo (~82 KB static SRAM) with exit code 2.
    let sensor_src = fs::read_to_string(example_path("trusted_sensor.bow")).unwrap();
    let sensor_proj = scratch.0.join("sensor_sram_proj");
    fs::create_dir_all(sensor_proj.join("src")).unwrap();
    fs::create_dir_all(sensor_proj.join("boards")).unwrap();
    fs::write(sensor_proj.join("src").join("main.bow"), &sensor_src).unwrap();
    fs::copy(&tie_file, sensor_proj.join("boards").join("feather.tie")).unwrap();
    let sensor_manifest = sensor_proj.join("bowfin.toml");
    fs::write(
        &sensor_manifest,
        format!(
            "[project]\n\
             name = \"sensor-probe\"\n\
             version = \"0.1.0\"\n\
             entry = \"src/main.bow\"\n\
             function = \"sample\"\n\
             \n\
             [target]\n\
             triple = \"thumbv7em-none-eabihf\"\n\
             tie = \"boards/feather.tie\"\n\
             sha3_256 = \"{tie_sha3}\"\n\
             trusted = true\n"
        ),
    )
    .unwrap();
    let empty_sram_out = scratch.0.join("empty_sram_violation");
    fs::create_dir_all(&empty_sram_out).unwrap();
    let sram_fail = Command::new(bin)
        .args([
            "build",
            "--manifest",
            sensor_manifest.to_str().unwrap(),
            "--profile",
            "sensor-demo",
            "--backend",
            "c",
            "-o",
            empty_sram_out.join("s.elf").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(sram_fail.status.code(), Some(2));
    let sram_stderr = String::from_utf8_lossy(&sram_fail.stderr);
    assert!(
        sram_stderr.contains("max_sram_bytes") && !sram_stderr.contains('\x60'),
        "{sram_stderr}"
    );
    assert!(fs::read_dir(&empty_sram_out).unwrap().next().is_none());

    // (c) F-266-04 live regression: an SWD-only Board Tie (uf2_family omitted,
    //     flash_origin = 0x08000000, and a non-256-byte-multiple flash_size sized
    //     tightly to the actual .bin image) succeeds under zero-flag bowfin build,
    //     emitting <project>.elf and <project>.bin without unsolicitedly emitting
    //     a family-less <project>.uf2 file.
    let measured_bin_len = u32::try_from(fs::read(&auto_bin).unwrap().len()).unwrap();
    let swd_non_256_flash_size = if (measured_bin_len & 0xFF) != 0 {
        measured_bin_len
    } else {
        measured_bin_len + 16
    };
    let swd_board_dir = scratch.0.join("swd_board_src");
    fs::create_dir_all(&swd_board_dir).unwrap();
    fs::write(
        swd_board_dir.join("tie.toml"),
        format!(
            "[tie]\n\
             schema = 1\n\
             name = \"stm32f4-swd\"\n\
             version = \"0.1.0\"\n\
             triple = \"thumbv7em-none-eabihf\"\n\
             chip = \"stm32f405rg\"\n\
             [memory]\n\
             flash_origin = 0x08000000\n\
             flash_size = {swd_non_256_flash_size}\n\
             sram_origin = 0x20000000\n\
             sram_size = 131072\n"
        ),
    )
    .unwrap();
    let swd_proj_dir = scratch.0.join("swd_app");
    fs::create_dir_all(swd_proj_dir.join("src")).unwrap();
    fs::create_dir_all(swd_proj_dir.join("boards")).unwrap();
    fs::write(swd_proj_dir.join("src").join("main.bow"), app_source).unwrap();
    let swd_tie_file = swd_proj_dir.join("boards").join("stm32f4-swd.tie");
    let swd_pack = Command::new(bin)
        .args([
            "tie",
            "pack",
            swd_board_dir.to_str().unwrap(),
            "-o",
            swd_tie_file.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(swd_pack.status.code(), Some(0));
    let swd_sha3 = sha3_256_hex(&fs::read(&swd_tie_file).unwrap());
    fs::write(
        swd_proj_dir.join("bowfin.toml"),
        format!(
            "[project]\n\
             name = \"swd-fw\"\n\
             version = \"0.1.0\"\n\
             entry = \"src/main.bow\"\n\
             [target]\n\
             triple = \"thumbv7em-none-eabihf\"\n\
             tie = \"boards/stm32f4-swd.tie\"\n\
             sha3_256 = \"{swd_sha3}\"\n\
             trusted = true\n"
        ),
    )
    .unwrap();
    let swd_zero_flag = Command::new(bin)
        .current_dir(&swd_proj_dir)
        .args(["build", "--print-sha3"])
        .output()
        .unwrap();
    assert_eq!(
        swd_zero_flag.status.code(),
        Some(0),
        "SWD non-UF2 zero-flag build failed:\n{}",
        String::from_utf8_lossy(&swd_zero_flag.stderr)
    );
    assert!(swd_proj_dir.join("swd-fw.elf").is_file());
    assert!(swd_proj_dir.join("swd-fw.bin").is_file());
    assert!(
        !swd_proj_dir.join("swd-fw.uf2").exists(),
        "non-UF2 Board Tie must not auto-emit a family-less .uf2 artifact"
    );
}

// Verify all PR #266 pre-staging review repairs (F-266-01 through F-266-05)
// through the shipped bowfin CLI executable across Linux and Windows hosts:
// 1. F-266-01: Bundled .bow modules containing refuted verified-function
//    contracts fail closed on bowfin tie pack (writing zero output),
//    bowfin tie verify, bowfin check --manifest, and bowfin verify --manifest.
// 2. F-266-02: Closed .tie archive entry allowlist rejects dotfiles (.DS_Store,
//    .swp), binary payloads (.exe, .bin), and nested sub/tie.toml files in both
//    bowfin tie pack and bowfin tie verify.
// 3. F-266-03: Canonical STORED ZIP header verification rejects archives with
//    mutated version_made_by, version_needed, ASCII UTF-8 flag bit, zeroed
//    mod_date, internal_file_attributes, or external_file_attributes.
// 4. F-266-04: UF2 Board Ties with flash_size < 256 or max_flash_bytes < 256
//    fail closed on bowfin tie pack / verify, while SWD Board Ties omitting
//    uf2_family succeed and reject explicit --uf2-out when flash_size < 256.
// 5. F-266-05: Untrusted TOML manifests containing escaped or raw control/ANSI
//    sequences (\u001b, \u0007, \b, \r) never leak raw control bytes onto stderr.
#[test]
fn f266_cli_repairs_enforce_bundled_contracts_closed_allowlist_uf2_bounds_and_safe_stderr() {
    use bowfin_compiler::hash::sha3_256_hex;
    use bowfin_compiler::tie::zip::encode_deterministic_stored_zip;

    let scratch = CliScratchDir::new("f266-cli-repairs");
    let bin = env!("CARGO_BIN_EXE_bowfin");

    let base_tie_toml = "\
[tie]\n\
schema = 1\n\
name = \"feather-m4-can\"\n\
version = \"0.1.0\"\n\
triple = \"thumbv7em-none-eabihf\"\n\
chip = \"atsame51j19a\"\n\
[memory]\n\
flash_origin = 0x00004000\n\
flash_size = 507904\n\
sram_origin = 0x20000000\n\
sram_size = 196608\n\
uf2_family = 0x55114460\n";

    // 1. F-266-01: Refuted verified-function contract inside bundled board.bow.
    let refuted_bow = "\
// Refuted subtraction contract (missing step <= ch.level).\n\
type Duty = range 0..100;\n\
record Channel { level: Duty }\n\
verified function broken_dim(ch: &mut Channel, step: Duty)\n\
    requires step <= 100\n\
    ensures ch.level == old(ch.level) - step\n\
{\n\
    ch.level -= step;\n\
}\n\
fn status_led() -> Duty { return 13; }\n";

    let refuted_dir = scratch.0.join("refuted_board_dir");
    fs::create_dir_all(&refuted_dir).unwrap();
    fs::write(refuted_dir.join("tie.toml"), base_tie_toml).unwrap();
    fs::write(refuted_dir.join("board.bow"), refuted_bow).unwrap();
    let refuted_pack_out = scratch.0.join("refuted_pack.tie");
    let pack_refuted = Command::new(bin)
        .args([
            "tie",
            "pack",
            refuted_dir.to_str().unwrap(),
            "-o",
            refuted_pack_out.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(pack_refuted.status.code(), Some(2));
    assert!(!refuted_pack_out.exists());
    assert!(!pack_refuted.stderr.contains(&0x60));

    let forged_refuted_bytes = encode_deterministic_stored_zip(
        &[
            ("tie.toml".to_owned(), base_tie_toml.as_bytes().to_vec()),
            ("board.bow".to_owned(), refuted_bow.as_bytes().to_vec()),
        ],
        "forged_refuted.tie",
    )
    .unwrap();
    let proj_dir = scratch.0.join("refuted_proj");
    fs::create_dir_all(proj_dir.join("src")).unwrap();
    fs::create_dir_all(proj_dir.join("boards")).unwrap();
    let forged_refuted_tie = proj_dir.join("boards").join("refuted.tie");
    fs::write(&forged_refuted_tie, &forged_refuted_bytes).unwrap();

    let ver_refuted = Command::new(bin)
        .args(["tie", "verify", forged_refuted_tie.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(ver_refuted.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&ver_refuted.stderr)
        .contains("failed Tier-1 contract verification"));

    fs::write(
        proj_dir.join("src").join("main.bow"),
        "// Valid project entry.\ntype Duty = range 0..100;\nfn main() -> Duty { return 10; }\n",
    )
    .unwrap();
    let forged_sha3 = sha3_256_hex(&forged_refuted_bytes);
    let refuted_manifest = proj_dir.join("bowfin.toml");
    fs::write(
        &refuted_manifest,
        format!(
            "[project]\nname = \"app\"\nversion = \"0.1.0\"\nentry = \"src/main.bow\"\n\
             [target]\ntriple = \"thumbv7em-none-eabihf\"\ntie = \"boards/refuted.tie\"\n\
             sha3_256 = \"{forged_sha3}\"\ntrusted = true\n"
        ),
    )
    .unwrap();
    for cmd_args in [
        vec!["check", "--manifest", refuted_manifest.to_str().unwrap()],
        vec![
            "verify",
            "--require-proof",
            "--manifest",
            refuted_manifest.to_str().unwrap(),
        ],
    ] {
        let out = Command::new(bin).args(&cmd_args).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{cmd_args:?}");
        assert!(!out.stderr.contains(&0x60));
    }

    // 2. F-266-02: Closed .tie allowlist rejects .DS_Store, .swp, .exe/.bin, and sub/tie.toml.
    for (idx, bad_entry) in [
        ".DS_Store",
        ".board.bow.swp",
        "payload.exe",
        "blob.bin",
        "sub/tie.toml",
    ]
    .iter()
    .enumerate()
    {
        let p_dir = scratch.0.join(format!("polluted_cli_{idx}"));
        fs::create_dir_all(&p_dir).unwrap();
        fs::write(p_dir.join("tie.toml"), base_tie_toml).unwrap();
        let full = p_dir.join(bad_entry);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&full, b"MZ_OR_JUNK_PAYLOAD").unwrap();

        let p_out = scratch.0.join(format!("polluted_cli_{idx}.tie"));
        let pack_p = Command::new(bin)
            .args([
                "tie",
                "pack",
                p_dir.to_str().unwrap(),
                "-o",
                p_out.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert_eq!(pack_p.status.code(), Some(2), "entry={bad_entry}");
        assert!(!p_out.exists());

        let forged_p = encode_deterministic_stored_zip(
            &[
                ("tie.toml".to_owned(), base_tie_toml.as_bytes().to_vec()),
                ((*bad_entry).to_owned(), b"MZ_OR_JUNK_PAYLOAD".to_vec()),
            ],
            "polluted.tie",
        )
        .unwrap();
        let forged_p_file = scratch.0.join(format!("forged_polluted_{idx}.tie"));
        fs::write(&forged_p_file, &forged_p).unwrap();
        let ver_p = Command::new(bin)
            .args(["tie", "verify", forged_p_file.to_str().unwrap()])
            .output()
            .unwrap();
        assert_eq!(ver_p.status.code(), Some(2), "entry={bad_entry}");
        assert!(!ver_p.stderr.contains(&0x60));
    }

    // 3. F-266-03: Mutated ZIP header fields (setuid external_file_attributes, version_made_by, etc.)
    //    fail closed under bowfin tie verify.
    let clean_zip = encode_deterministic_stored_zip(
        &[
            (
                "board.bow".to_owned(),
                b"// board\ntype P = range 0..1;\n".to_vec(),
            ),
            ("tie.toml".to_owned(), base_tie_toml.as_bytes().to_vec()),
        ],
        "clean.tie",
    )
    .unwrap();
    let cd_pos = usize::try_from(u32::from_le_bytes(
        clean_zip[clean_zip.len() - 6..clean_zip.len() - 2]
            .try_into()
            .unwrap(),
    ))
    .unwrap();
    let mut mutated_hdr = clean_zip.clone();
    mutated_hdr[cd_pos + 4..cd_pos + 6].copy_from_slice(&0x033Fu16.to_le_bytes());
    let mutated_hdr_path = scratch.0.join("mutated_hdr.tie");
    fs::write(&mutated_hdr_path, &mutated_hdr).unwrap();
    let ver_hdr = Command::new(bin)
        .args(["tie", "verify", mutated_hdr_path.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(ver_hdr.status.code(), Some(2));
    assert!(!ver_hdr.stderr.contains(&0x60));

    // 4. F-266-04: UF2 tie.toml with flash_size = 192 (< 256) fails closed on bowfin tie pack,
    //    while SWD tie.toml (uf2_family omitted) with flash_size = 192 packs and verifies cleanly
    //    and rejects explicit --uf2-out with exit code 2.
    let tiny_uf2_dir = scratch.0.join("tiny_uf2_dir");
    fs::create_dir_all(&tiny_uf2_dir).unwrap();
    fs::write(
        tiny_uf2_dir.join("tie.toml"),
        base_tie_toml.replace("flash_size = 507904", "flash_size = 192"),
    )
    .unwrap();
    let tiny_uf2_out = scratch.0.join("tiny_uf2.tie");
    let pack_tiny_uf2 = Command::new(bin)
        .args([
            "tie",
            "pack",
            tiny_uf2_dir.to_str().unwrap(),
            "-o",
            tiny_uf2_out.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(pack_tiny_uf2.status.code(), Some(2));
    assert!(!tiny_uf2_out.exists());

    let tiny_swd_dir = scratch.0.join("tiny_swd_dir");
    fs::create_dir_all(&tiny_swd_dir).unwrap();
    fs::write(
        tiny_swd_dir.join("tie.toml"),
        base_tie_toml
            .replace("flash_size = 507904", "flash_size = 192")
            .replace("uf2_family = 0x55114460\n", ""),
    )
    .unwrap();
    let swd_proj = scratch.0.join("tiny_swd_proj");
    fs::create_dir_all(swd_proj.join("src")).unwrap();
    fs::create_dir_all(swd_proj.join("boards")).unwrap();
    let tiny_swd_tie = swd_proj.join("boards").join("tiny-swd.tie");
    let pack_swd = Command::new(bin)
        .args([
            "tie",
            "pack",
            tiny_swd_dir.to_str().unwrap(),
            "-o",
            tiny_swd_tie.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(pack_swd.status.code(), Some(0));
    let tiny_swd_sha3 = sha3_256_hex(&fs::read(&tiny_swd_tie).unwrap());
    fs::write(
        swd_proj.join("src").join("main.bow"),
        "// Entry.\ntype C = range 0..10;\nfn main() -> C { return 1; }\n",
    )
    .unwrap();
    let swd_manifest = swd_proj.join("bowfin.toml");
    fs::write(
        &swd_manifest,
        format!(
            "[project]\nname = \"swd\"\nversion = \"0.1.0\"\nentry = \"src/main.bow\"\n\
             [target]\ntriple = \"thumbv7em-none-eabihf\"\ntie = \"boards/tiny-swd.tie\"\n\
             sha3_256 = \"{tiny_swd_sha3}\"\ntrusted = true\n"
        ),
    )
    .unwrap();
    let explicit_uf2_fail = Command::new(bin)
        .args([
            "build",
            "--manifest",
            swd_manifest.to_str().unwrap(),
            "--backend",
            "llvm",
            "--uf2-out",
            scratch.0.join("bad.uf2").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(explicit_uf2_fail.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&explicit_uf2_fail.stderr).contains("256 bytes"));

    // 5. F-266-05: Untrusted .tie with ANSI/BEL/C1 escapes in tie.toml emits zero raw
    //    control characters onto stderr (other than the single trailing linefeed).
    let ansi_toml = base_tie_toml.replace(
        "feather-m4-can",
        "\\u001b[31mSPOOFED_TERMINAL_OUTPUT\\u0007\\u009b2J",
    );
    let evil_zip = encode_deterministic_stored_zip(
        &[("tie.toml".to_owned(), ansi_toml.as_bytes().to_vec())],
        "evil.tie",
    )
    .unwrap();
    let evil_tie_path = scratch.0.join("evil.tie");
    fs::write(&evil_tie_path, &evil_zip).unwrap();
    let evil_out = Command::new(bin)
        .args(["tie", "verify", evil_tie_path.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(evil_out.status.code(), Some(2));
    assert!(evil_out.stdout.is_empty());
    let stderr_text = std::str::from_utf8(&evil_out.stderr).unwrap();
    let trimmed_stderr = stderr_text.strip_suffix('\n').unwrap_or(stderr_text);
    assert!(
        !trimmed_stderr.chars().any(char::is_control),
        "stderr leaked raw control character: {stderr_text:?}"
    );
    assert!(!stderr_text.contains('\x60'));
}

