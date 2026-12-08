use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

fn mimoid_link_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_mimoid-link"))
}

fn temp_file(name: &str) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "mimoid_link_test_{}_{}_{}",
        std::process::id(),
        n,
        name
    ))
}

fn run_link(args: &[&str], remove_no_fork: bool) -> Output {
    let mut cmd = Command::new(mimoid_link_bin());
    cmd.args(args);
    if remove_no_fork {
        cmd.env_remove("MOLD_NO_FORK");
    }
    cmd.output().expect("execute mimoid-link")
}

fn push_cstr(buf: &mut Vec<u8>, s: &str) -> u32 {
    let off = buf.len() as u32;
    buf.extend_from_slice(s.as_bytes());
    buf.push(0);
    off
}

fn align_up(v: usize, align: usize) -> usize {
    (v + align - 1) & !(align - 1)
}

#[allow(clippy::too_many_arguments)]
fn write_shdr(
    buf: &mut [u8],
    idx: usize,
    name: u32,
    sh_type: u32,
    flags: u64,
    offset: u64,
    size: u64,
    link: u32,
    info: u32,
    addralign: u64,
    entsize: u64,
) {
    let base = idx * 64;
    buf[base..base + 4].copy_from_slice(&name.to_le_bytes());
    buf[base + 4..base + 8].copy_from_slice(&sh_type.to_le_bytes());
    buf[base + 8..base + 16].copy_from_slice(&flags.to_le_bytes());
    // sh_addr = 0
    buf[base + 24..base + 32].copy_from_slice(&offset.to_le_bytes());
    buf[base + 32..base + 40].copy_from_slice(&size.to_le_bytes());
    buf[base + 40..base + 44].copy_from_slice(&link.to_le_bytes());
    buf[base + 44..base + 48].copy_from_slice(&info.to_le_bytes());
    buf[base + 48..base + 56].copy_from_slice(&addralign.to_le_bytes());
    buf[base + 56..base + 64].copy_from_slice(&entsize.to_le_bytes());
}

fn minimal_elf64_obj(e_machine: u16, with_undef_sym: bool) -> Vec<u8> {
    let text: Vec<u8> = if e_machine == 62 {
        if with_undef_sym {
            // call missing_sym; ret
            vec![0xe8, 0x00, 0x00, 0x00, 0x00, 0xc3]
        } else {
            // mov eax, 42; ret
            vec![0xb8, 0x2a, 0x00, 0x00, 0x00, 0xc3]
        }
    } else {
        // AArch64: mov w0, #42; ret
        let mut v = Vec::new();
        v.extend_from_slice(&0x5280_0540u32.to_le_bytes());
        v.extend_from_slice(&0xd65f_03c0u32.to_le_bytes());
        v
    };

    let mut shstrtab = vec![0u8];
    let sh_text = push_cstr(&mut shstrtab, ".text");
    let sh_rela = push_cstr(&mut shstrtab, ".rela.text");
    let sh_symtab = push_cstr(&mut shstrtab, ".symtab");
    let sh_strtab = push_cstr(&mut shstrtab, ".strtab");
    let sh_shstrtab = push_cstr(&mut shstrtab, ".shstrtab");

    let mut strtab = vec![0u8];
    let sym_start = push_cstr(&mut strtab, "_start");
    let sym_undef = if with_undef_sym {
        Some(push_cstr(&mut strtab, "missing_sym"))
    } else {
        None
    };

    let mut symtab = vec![0u8; 24]; // null symbol
    let mut push_sym = |st_name: u32, st_info: u8, st_shndx: u16, st_size: u64| {
        let mut e = [0u8; 24];
        e[0..4].copy_from_slice(&st_name.to_le_bytes());
        e[4] = st_info;
        e[6..8].copy_from_slice(&st_shndx.to_le_bytes());
        e[16..24].copy_from_slice(&st_size.to_le_bytes());
        symtab.extend_from_slice(&e);
    };
    push_sym(sym_start, 0x12, 1, text.len() as u64); // STB_GLOBAL | STT_FUNC
    if let Some(undef_name) = sym_undef {
        push_sym(undef_name, 0x10, 0, 0); // STB_GLOBAL | STT_NOTYPE, SHN_UNDEF
    }

    let mut rela = Vec::new();
    if with_undef_sym {
        let mut r = [0u8; 24];
        r[0..8].copy_from_slice(&1u64.to_le_bytes());
        let r_info: u64 = (2u64 << 32) | 4u64; // R_X86_64_PLT32
        r[8..16].copy_from_slice(&r_info.to_le_bytes());
        r[16..24].copy_from_slice(&(-4i64).to_le_bytes());
        rela.extend_from_slice(&r);
    }

    let text_off = 64;
    let rela_off = align_up(text_off + text.len(), 8);
    let symtab_off = align_up(rela_off + rela.len(), 8);
    let strtab_off = symtab_off + symtab.len();
    let shstrtab_off = strtab_off + strtab.len();
    let shoff = align_up(shstrtab_off + shstrtab.len(), 8);
    let shnum = 6usize;
    let total = shoff + shnum * 64;

    let mut out = vec![0u8; total];
    // ELF64 EHDR
    out[0..4].copy_from_slice(b"\x7fELF");
    out[4] = 2; // ELFCLASS64
    out[5] = 1; // ELFDATA2LSB
    out[6] = 1; // EV_CURRENT
    out[16..18].copy_from_slice(&1u16.to_le_bytes()); // ET_REL
    out[18..20].copy_from_slice(&e_machine.to_le_bytes());
    out[20..24].copy_from_slice(&1u32.to_le_bytes());
    out[40..48].copy_from_slice(&(shoff as u64).to_le_bytes());
    out[52..54].copy_from_slice(&64u16.to_le_bytes());
    out[58..60].copy_from_slice(&64u16.to_le_bytes());
    out[60..62].copy_from_slice(&(shnum as u16).to_le_bytes());
    out[62..64].copy_from_slice(&5u16.to_le_bytes());

    out[text_off..text_off + text.len()].copy_from_slice(&text);
    out[rela_off..rela_off + rela.len()].copy_from_slice(&rela);
    out[symtab_off..symtab_off + symtab.len()].copy_from_slice(&symtab);
    out[strtab_off..strtab_off + strtab.len()].copy_from_slice(&strtab);
    out[shstrtab_off..shstrtab_off + shstrtab.len()].copy_from_slice(&shstrtab);

    let sh = &mut out[shoff..];
    write_shdr(
        sh,
        1,
        sh_text,
        1,
        6,
        text_off as u64,
        text.len() as u64,
        0,
        0,
        16,
        0,
    );
    write_shdr(
        sh,
        2,
        sh_rela,
        4,
        0x40,
        rela_off as u64,
        rela.len() as u64,
        3,
        1,
        8,
        24,
    );
    write_shdr(
        sh,
        3,
        sh_symtab,
        2,
        0,
        symtab_off as u64,
        symtab.len() as u64,
        4,
        1,
        8,
        24,
    );
    write_shdr(
        sh,
        4,
        sh_strtab,
        3,
        0,
        strtab_off as u64,
        strtab.len() as u64,
        0,
        0,
        1,
        0,
    );
    write_shdr(
        sh,
        5,
        sh_shstrtab,
        3,
        0,
        shstrtab_off as u64,
        shstrtab.len() as u64,
        0,
        0,
        1,
        0,
    );

    out
}

#[test]
fn i2_cli_validation_errors_return_exit_code_2() {
    let out_path = temp_file("cli_err_out");
    let dummy_in = temp_file("cli_err_in.o");
    fs::write(&dummy_in, b"x").expect("write dummy");

    for args in [
        vec![
            "--target",
            "wasm32-unknown-unknown",
            "-o",
            out_path.to_str().unwrap(),
            dummy_in.to_str().unwrap(),
        ],
        vec![
            "--target",
            "unknown-target-triple",
            "-o",
            out_path.to_str().unwrap(),
            dummy_in.to_str().unwrap(),
        ],
        vec![
            "--target",
            "x86_64-unknown-linux-musl",
            dummy_in.to_str().unwrap(),
        ],
        vec![
            "--target",
            "x86_64-unknown-linux-musl",
            "-o",
            out_path.to_str().unwrap(),
        ],
        vec![
            "--target",
            "x86_64-unknown-linux-musl",
            "-o",
            out_path.to_str().unwrap(),
            dummy_in.to_str().unwrap(),
            "--linker-arg",
        ],
    ] {
        let res = run_link(&args, true);
        assert_eq!(res.status.code(), Some(2), "expected exit 2 for {args:?}");
        assert!(!res.stderr.is_empty(), "expected stderr for {args:?}");
    }

    let _ = fs::remove_file(&dummy_in);
    let _ = fs::remove_file(&out_path);
}

#[test]
fn i3_elf64_consecutive_failures_then_success_and_parallel_isolation() {
    let bad_obj = temp_file("bad.o");
    let undef_obj = temp_file("undef.o");
    let ok_x64_obj = temp_file("ok_x64.o");
    let ok_arm64_obj = temp_file("ok_arm64.o");

    fs::write(&bad_obj, b"NOT_ELF").expect("write bad obj");
    fs::write(&undef_obj, minimal_elf64_obj(62, true)).expect("write undef obj");
    fs::write(&ok_x64_obj, minimal_elf64_obj(62, false)).expect("write ok x64 obj");
    fs::write(&ok_arm64_obj, minimal_elf64_obj(183, false)).expect("write ok arm64 obj");

    let out_bad = temp_file("out_bad.elf");
    let out_undef = temp_file("out_undef.elf");
    let out_ok_x64 = temp_file("out_ok_x64.elf");
    let out_ok_arm64 = temp_file("out_ok_arm64.elf");

    // 1st failure: corrupt object
    let r1 = run_link(
        &[
            "--target",
            "x86_64-unknown-linux-musl",
            "-o",
            out_bad.to_str().unwrap(),
            bad_obj.to_str().unwrap(),
        ],
        true,
    );
    assert!(!r1.status.success(), "1st link with corrupt obj must fail");
    assert!(!r1.stderr.is_empty());

    // 2nd failure: unresolved symbol
    let r2 = run_link(
        &[
            "--target",
            "x86_64-unknown-linux-musl",
            "-o",
            out_undef.to_str().unwrap(),
            undef_obj.to_str().unwrap(),
        ],
        true,
    );
    assert!(!r2.status.success(), "2nd link with missing_sym must fail");
    assert!(String::from_utf8_lossy(&r2.stderr).contains("missing_sym"));

    // 3rd run: valid x86_64 ELF64 link succeeds
    let r3 = run_link(
        &[
            "--target",
            "x86_64-unknown-linux-musl",
            "-o",
            out_ok_x64.to_str().unwrap(),
            ok_x64_obj.to_str().unwrap(),
        ],
        true,
    );
    assert!(
        r3.status.success(),
        "3rd link must succeed: {}",
        String::from_utf8_lossy(&r3.stderr)
    );
    let x64_bytes = fs::read(&out_ok_x64).expect("read x64 elf");
    assert!(x64_bytes.starts_with(b"\x7fELF\x02\x01\x01"));
    assert_eq!(u16::from_le_bytes([x64_bytes[16], x64_bytes[17]]), 2); // ET_EXEC
    assert_eq!(u16::from_le_bytes([x64_bytes[18], x64_bytes[19]]), 62); // EM_X86_64

    // AArch64 ELF64 link succeeds
    let r4 = run_link(
        &[
            "--target",
            "aarch64-unknown-linux-gnu",
            "-o",
            out_ok_arm64.to_str().unwrap(),
            ok_arm64_obj.to_str().unwrap(),
        ],
        true,
    );
    assert!(
        r4.status.success(),
        "aarch64 ELF64 link must succeed: {}",
        String::from_utf8_lossy(&r4.stderr)
    );
    let arm64_bytes = fs::read(&out_ok_arm64).expect("read arm64 elf");
    assert!(arm64_bytes.starts_with(b"\x7fELF\x02\x01\x01"));
    assert_eq!(u16::from_le_bytes([arm64_bytes[18], arm64_bytes[19]]), 183); // EM_AARCH64

    // Parallel links mixing failure and success do not interfere
    std::thread::scope(|s| {
        for idx in 0..4 {
            let undef = &undef_obj;
            let ok = &ok_x64_obj;
            s.spawn(move || {
                let p = temp_file(&format!("par_{idx}.elf"));
                let (in_obj, expect_ok) = if idx % 2 == 0 {
                    (undef.as_path(), false)
                } else {
                    (ok.as_path(), true)
                };
                let res = run_link(
                    &[
                        "--target",
                        "x86_64-unknown-linux-gnu",
                        "-o",
                        p.to_str().unwrap(),
                        in_obj.to_str().unwrap(),
                    ],
                    true,
                );
                assert_eq!(res.status.success(), expect_ok, "parallel idx={idx}");
                let _ = fs::remove_file(&p);
            });
        }
    });

    for p in [
        bad_obj,
        undef_obj,
        ok_x64_obj,
        ok_arm64_obj,
        out_bad,
        out_undef,
        out_ok_x64,
        out_ok_arm64,
    ] {
        let _ = fs::remove_file(p);
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn i4_macho_multi_object_link_and_failure_isolation() {
    let sdk_out = Command::new("xcrun")
        .arg("--show-sdk-path")
        .output()
        .expect("xcrun --show-sdk-path");
    assert!(sdk_out.status.success());
    let sdk = String::from_utf8(sdk_out.stdout).unwrap().trim().to_owned();
    assert!(Path::new(&sdk).is_dir());

    let helper_c = temp_file("helper.c");
    let main_c = temp_file("main.c");
    let helper_o = temp_file("helper.o");
    let main_o = temp_file("main.o");

    fs::write(
        &helper_c,
        "#include <stdint.h>\nint64_t add_one(int64_t x) { return x + 1; }\n",
    )
    .unwrap();
    fs::write(
        &main_c,
        "#include <stdint.h>\n#include <stdio.h>\nextern int64_t add_one(int64_t x);\nint main(void) { printf(\"ok:%lld\\n\", (long long)add_one(41)); return 0; }\n",
    )
    .unwrap();

    for (src, obj) in [(&helper_c, &helper_o), (&main_c, &main_o)] {
        let cc = Command::new("cc")
            .args([
                "-c",
                "-O2",
                src.to_str().unwrap(),
                "-o",
                obj.to_str().unwrap(),
            ])
            .output()
            .expect("compile C test object");
        assert!(
            cc.status.success(),
            "{}",
            String::from_utf8_lossy(&cc.stderr)
        );
    }

    // Consecutive Mach-O link failures before valid link
    let bad_exe = temp_file("macho_bad");
    for _ in 0..2 {
        let fail_res = run_link(
            &[
                "--target",
                "aarch64-apple-darwin",
                "-o",
                bad_exe.to_str().unwrap(),
                main_o.to_str().unwrap(),
                "--linker-arg",
                "-syslibroot",
                "--linker-arg",
                &sdk,
                "--linker-arg",
                "-lSystem",
            ],
            true,
        );
        assert!(!fail_res.status.success(), "missing helper.o must fail");
    }

    // Valid Mach-O link combining main.o + helper.o
    let ok_exe = temp_file("macho_ok");
    let ok_res = run_link(
        &[
            "--target",
            "aarch64-apple-darwin",
            "-o",
            ok_exe.to_str().unwrap(),
            main_o.to_str().unwrap(),
            helper_o.to_str().unwrap(),
            "--linker-arg",
            "-syslibroot",
            "--linker-arg",
            &sdk,
            "--linker-arg",
            "-lSystem",
        ],
        true,
    );
    assert!(
        ok_res.status.success(),
        "Mach-O link failed: {}",
        String::from_utf8_lossy(&ok_res.stderr)
    );

    let run = Command::new(&ok_exe).output().expect("run Mach-O exe");
    assert!(
        run.status.success(),
        "Mach-O exe exited with {:?}: {}",
        run.status,
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&run.stdout), "ok:42\n");

    for p in [helper_c, main_c, helper_o, main_o, bad_exe, ok_exe] {
        let _ = fs::remove_file(p);
    }
}
