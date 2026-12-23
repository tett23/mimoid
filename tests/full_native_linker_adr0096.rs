use std::fs;
use std::path::PathBuf;
use std::process::Command;

use mimoid::native::elf::{ElfMachine, emit_elf_obj};
use mimoid::native::linker::{
    IcfMode, LinkConfig, LinkInput, LinkOutputKind, LinkTargetFormat, link_with_stats,
};
use mimoid::native::macho::emit_macho_obj;
use mimoid::native::{
    NativeObject, NativeOsKind, NativeReloc, NativeSymbol, RelocKind, RelocTarget,
};
use mimoid::{CompileOptions, EmitKind, TargetTriple, compile_ast_json};

fn simple_main_json(ret_val: i64) -> String {
    format!(
        r#"{{
          "decls": [
            {{
              "kind": "sig",
              "pub": true,
              "name": "main",
              "constraints": [],
              "ty": {{"kind": "con", "name": "Int", "args": []}}
            }},
            {{
              "kind": "eq",
              "name": "main",
              "pats": [],
              "rhs": {{"kind": "plain", "expr": {{"kind": "num", "val": "{ret_val}"}}}},
              "wheres": []
            }}
          ]
        }}"#
    )
}

fn make_arm64_ret_obj(
    fn_name: &str,
    ret_imm: u16,
    is_global: bool,
    is_entry: bool,
    calls: &[(&str, usize)],
    externs: &[&str],
) -> NativeObject {
    // Emit simple ARM64 instructions:
    // For each call: BL 0 (0x9400_0000)
    // Then MOVZ X0, #ret_imm (0xD280_0000 | (ret_imm << 5))
    // Then RET (0xD65F_03C0)
    let mut text = Vec::new();
    let mut relocs = Vec::new();
    for (target, _) in calls {
        let off = text.len();
        text.extend_from_slice(&0x9400_0000u32.to_le_bytes());
        relocs.push(NativeReloc {
            offset: off,
            kind: RelocKind::Aarch64Call26,
            target: RelocTarget::Func((*target).to_owned()),
        });
    }
    let movz = 0xD280_0000u32 | (u32::from(ret_imm) << 5);
    text.extend_from_slice(&movz.to_le_bytes());
    text.extend_from_slice(&0xD65F_03C0u32.to_le_bytes());

    NativeObject {
        text_align: 16,
        text,
        rodata: Vec::new(),
        data_size: 0,
        symbols: vec![NativeSymbol {
            name: fn_name.to_owned(),
            offset: 0,
            is_global,
        }],
        relocs,
        extern_imports: externs.iter().map(|s| (*s).to_owned()).collect(),
        entry_offset: if is_entry { Some(0) } else { None },
    }
}

fn build_gnu_ar(members: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::from(&b"!<arch>\n"[..]);
    for (name, data) in members {
        let short_name = format!("{name}/");
        let hdr = format!(
            "{short_name:<16}0           0     0     100644  {:<10}`\n",
            data.len()
        );
        assert_eq!(hdr.len(), 60);
        out.extend_from_slice(hdr.as_bytes());
        out.extend_from_slice(data);
        if data.len() % 2 == 1 {
            out.push(b'\n');
        }
    }
    out
}

fn find_elf_section_names(bytes: &[u8]) -> Vec<String> {
    if bytes.len() < 64 || &bytes[0..4] != b"\x7fELF" {
        return Vec::new();
    }
    let shoff = u64::from_le_bytes(bytes[40..48].try_into().unwrap()) as usize;
    let shentsize = u16::from_le_bytes(bytes[58..60].try_into().unwrap()) as usize;
    let shnum = u16::from_le_bytes(bytes[60..62].try_into().unwrap()) as usize;
    let shstrndx = u16::from_le_bytes(bytes[62..64].try_into().unwrap()) as usize;
    if shoff == 0 || shnum == 0 || shstrndx >= shnum {
        return Vec::new();
    }
    let str_sh_off = shoff + shstrndx * shentsize;
    let str_off =
        u64::from_le_bytes(bytes[str_sh_off + 24..str_sh_off + 32].try_into().unwrap()) as usize;
    let str_size =
        u64::from_le_bytes(bytes[str_sh_off + 32..str_sh_off + 40].try_into().unwrap()) as usize;
    let strtab = &bytes[str_off..str_off + str_size];

    let mut names = Vec::new();
    for i in 0..shnum {
        let off = shoff + i * shentsize;
        let name_off = u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap()) as usize;
        if name_off < strtab.len() {
            let end = strtab[name_off..]
                .iter()
                .position(|&b| b == 0)
                .map(|p| name_off + p)
                .unwrap_or(strtab.len());
            names.push(String::from_utf8_lossy(&strtab[name_off..end]).into_owned());
        }
    }
    names
}

#[test]
fn adr0096_i1_zero_deps_and_single_obj_compat() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let cargo_toml =
        fs::read_to_string(manifest_dir.join("Cargo.toml")).expect("Cargo.toml must be readable");
    let deps_section = cargo_toml
        .split("[dependencies]")
        .nth(1)
        .expect("[dependencies] section must exist");
    let non_empty_dep_lines: Vec<&str> = deps_section
        .lines()
        .take_while(|l| !l.trim_start().starts_with('['))
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.contains("path = \"crates/"))
        .collect();
    assert!(
        non_empty_dep_lines.is_empty(),
        "root Cargo.toml [dependencies] must have no external dependencies, found: {non_empty_dep_lines:?}"
    );

    let json = simple_main_json(42);
    for (target, magic) in [
        (
            TargetTriple::Aarch64AppleDarwin,
            &[0xCF, 0xFA, 0xED, 0xFE][..],
        ),
        (TargetTriple::Aarch64UnknownLinuxGnu, b"\x7fELF"),
        (TargetTriple::X86_64UnknownLinuxGnu, b"\x7fELF"),
        (TargetTriple::X86_64UnknownLinuxMusl, b"\x7fELF"),
        (TargetTriple::Wasm32Wasip1, b"\0asm"),
    ] {
        let opts = CompileOptions {
            target,
            emit: EmitKind::Exe,
            ..CompileOptions::default()
        };
        let out = compile_ast_json(&json, &opts)
            .unwrap_or_else(|e| panic!("single-obj compile failed for {target:?}: {e}"));
        assert!(
            out.artifact.starts_with(magic),
            "unexpected magic for {target:?}"
        );
    }
}

#[test]
fn adr0096_i2_multi_obj_and_archive_resolution() {
    // Main object calls `helper_needed` (not `helper_unused`).
    let main_obj = make_arm64_ret_obj(
        "_main",
        0,
        true,
        true,
        &[("_helper_needed", 0)],
        &["_helper_needed"],
    );
    let needed_obj = make_arm64_ret_obj("_helper_needed", 7, true, false, &[], &[]);
    let unused_obj = make_arm64_ret_obj("_helper_unused", 99, true, false, &[], &[]);

    let needed_macho = emit_macho_obj(&needed_obj);
    let unused_macho = emit_macho_obj(&unused_obj);
    let archive_macho = build_gnu_ar(&[("needed.o", &needed_macho), ("unused.o", &unused_macho)]);

    let cfg_macho = LinkConfig {
        format: LinkTargetFormat::MachoArm64,
        output_kind: LinkOutputKind::StaticExecutable,
        entry_symbol: "_main".to_owned(),
        gc_sections: false,
        icf: IcfMode::None,
        library_paths: Vec::new(),
        libraries: Vec::new(),
        syslibroot: None,
    };

    let res = link_with_stats(
        &[
            LinkInput::InMemory(main_obj.clone()),
            LinkInput::Bytes {
                name: "libhelper.a".to_owned(),
                data: archive_macho,
            },
        ],
        &cfg_macho,
    )
    .expect("multi-object + archive link must succeed");

    assert!(res.bytes.starts_with(&[0xCF, 0xFA, 0xED, 0xFE]));
    assert!(
        res.archive_members_loaded
            .iter()
            .any(|m| m.contains("needed.o")),
        "needed archive member must be loaded: {:?}",
        res.archive_members_loaded
    );
    assert!(
        !res.archive_members_loaded
            .iter()
            .any(|m| m.contains("unused.o")),
        "unused archive member must not be loaded: {:?}",
        res.archive_members_loaded
    );

    // Unresolved symbol must return explicit error without panic.
    let broken_obj = make_arm64_ret_obj(
        "_main",
        0,
        true,
        true,
        &[("_missing_symbol_xyz", 0)],
        &["_missing_symbol_xyz"],
    );
    let err = link_with_stats(&[LinkInput::InMemory(broken_obj)], &cfg_macho)
        .expect_err("unresolved symbol must fail");
    assert!(
        err.to_string().contains("_missing_symbol_xyz"),
        "error must mention missing symbol: {err}"
    );

    // Missing entry symbol must return explicit error without panic.
    let no_entry = make_arm64_ret_obj("_not_main", 1, true, false, &[], &[]);
    let err_entry = link_with_stats(&[LinkInput::InMemory(no_entry)], &cfg_macho)
        .expect_err("missing entry symbol must fail");
    assert!(
        err_entry.to_string().contains("_main"),
        "error must mention missing entry symbol: {err_entry}"
    );

    // ELF64 multi-obj + archive test
    let elf_main = make_arm64_ret_obj(
        "_start",
        0,
        true,
        true,
        &[("helper_needed", 0)],
        &["helper_needed"],
    );
    let elf_needed = emit_elf_obj(
        &make_arm64_ret_obj("helper_needed", 5, true, false, &[], &[]),
        ElfMachine::Aarch64,
        NativeOsKind::LinuxGnu,
    );
    let elf_unused = emit_elf_obj(
        &make_arm64_ret_obj("helper_unused", 9, true, false, &[], &[]),
        ElfMachine::Aarch64,
        NativeOsKind::LinuxGnu,
    );
    let elf_ar = build_gnu_ar(&[("needed.o", &elf_needed), ("unused.o", &elf_unused)]);
    let cfg_elf = LinkConfig {
        format: LinkTargetFormat::Elf64Aarch64,
        output_kind: LinkOutputKind::StaticExecutable,
        entry_symbol: "_start".to_owned(),
        gc_sections: false,
        icf: IcfMode::None,
        library_paths: Vec::new(),
        libraries: Vec::new(),
        syslibroot: None,
    };
    let elf_res = link_with_stats(
        &[
            LinkInput::InMemory(elf_main),
            LinkInput::Bytes {
                name: "libelf.a".to_owned(),
                data: elf_ar,
            },
        ],
        &cfg_elf,
    )
    .expect("ELF64 archive link must succeed");
    assert!(elf_res.bytes.starts_with(b"\x7fELF"));
    assert!(
        elf_res
            .archive_members_loaded
            .iter()
            .any(|m| m.contains("needed.o"))
    );
    assert!(
        !elf_res
            .archive_members_loaded
            .iter()
            .any(|m| m.contains("unused.o"))
    );
}

#[test]
fn adr0096_i3_dynamic_got_plt_and_chained_fixups() {
    // 1. ELF64 dynamic executable with external call (`puts`)
    let elf_main = make_arm64_ret_obj("_start", 0, true, true, &[("puts", 0)], &["puts"]);
    let cfg_elf_dyn = LinkConfig {
        format: LinkTargetFormat::Elf64Aarch64,
        output_kind: LinkOutputKind::DynamicExecutable,
        entry_symbol: "_start".to_owned(),
        gc_sections: false,
        icf: IcfMode::None,
        library_paths: Vec::new(),
        libraries: vec!["c".to_owned()],
        syslibroot: None,
    };
    let elf_dyn = link_with_stats(&[LinkInput::InMemory(elf_main)], &cfg_elf_dyn)
        .expect("ELF64 dynamic link must succeed");
    let sec_names = find_elf_section_names(&elf_dyn.bytes);
    for required in [
        ".interp",
        ".dynsym",
        ".dynstr",
        ".gnu.hash",
        ".got",
        ".got.plt",
        ".plt",
        ".dynamic",
    ] {
        assert!(
            sec_names.iter().any(|n| n == required),
            "ELF64 dynamic output missing section {required}: {sec_names:?}"
        );
    }
    if cfg!(all(target_os = "linux", target_arch = "aarch64"))
        && std::path::Path::new("/usr/bin/objdump").exists()
    {
        let tmp_elf =
            std::env::temp_dir().join(format!("mimoid_adr0096_elf_{}.out", std::process::id()));
        fs::write(&tmp_elf, &elf_dyn.bytes).unwrap();
        let objdump_out = Command::new("/usr/bin/objdump")
            .args(["-d", "-p", tmp_elf.to_str().unwrap()])
            .output()
            .expect("objdump must run");
        let _ = fs::remove_file(&tmp_elf);
        assert!(
            objdump_out.status.success(),
            "objdump failed on ELF64 dynamic output: {}",
            String::from_utf8_lossy(&objdump_out.stderr)
        );
    } else if std::path::Path::new("/usr/bin/readelf").exists() {
        let tmp_elf =
            std::env::temp_dir().join(format!("mimoid_adr0096_elf_{}.out", std::process::id()));
        fs::write(&tmp_elf, &elf_dyn.bytes).unwrap();
        let readelf_out = Command::new("/usr/bin/readelf")
            .args(["-h", "-S", "-d", tmp_elf.to_str().unwrap()])
            .output()
            .expect("readelf must run");
        let _ = fs::remove_file(&tmp_elf);
        assert!(
            readelf_out.status.success(),
            "readelf failed on ELF64 dynamic output: {}",
            String::from_utf8_lossy(&readelf_out.stderr)
        );
    }

    // 2. Mach-O dynamic executable linking C object + -lSystem on macOS aarch64 host
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        let tmp_dir =
            std::env::temp_dir().join(format!("mimoid_adr0096_i3_{}", std::process::id()));
        fs::create_dir_all(&tmp_dir).unwrap();
        let c_path = tmp_dir.join("hello.c");
        let o_path = tmp_dir.join("hello.o");
        let exe_path = tmp_dir.join("hello_exe");
        fs::write(
            &c_path,
            r#"
#include <stdio.h>
int main(void) {
    puts("adr0096-ok");
    return 0;
}
"#,
        )
        .unwrap();

        let cc_status = Command::new("cc")
            .args([
                "-c",
                c_path.to_str().unwrap(),
                "-o",
                o_path.to_str().unwrap(),
            ])
            .status()
            .expect("cc must run on macOS");
        assert!(cc_status.success(), "cc -c failed");

        let obj_bytes = fs::read(&o_path).unwrap();
        let cfg_macho_dyn = LinkConfig {
            format: LinkTargetFormat::MachoArm64,
            output_kind: LinkOutputKind::DynamicExecutable,
            entry_symbol: "_main".to_owned(),
            gc_sections: true,
            icf: IcfMode::Safe,
            library_paths: Vec::new(),
            libraries: vec!["System".to_owned()],
            syslibroot: None,
        };
        let res = link_with_stats(
            &[LinkInput::Bytes {
                name: "hello.o".to_owned(),
                data: obj_bytes,
            }],
            &cfg_macho_dyn,
        )
        .expect("Mach-O dynamic link with -lSystem must succeed");

        assert!(res.bytes.windows(b"__stubs".len()).any(|w| w == b"__stubs"));
        assert!(res.bytes.windows(b"__got".len()).any(|w| w == b"__got"));

        fs::write(&exe_path, &res.bytes).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&exe_path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let run_out = Command::new(&exe_path)
            .output()
            .expect("linked Mach-O binary must execute");
        assert!(
            run_out.status.success(),
            "linked Mach-O binary exited with {:?}, stderr: {}",
            run_out.status,
            String::from_utf8_lossy(&run_out.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&run_out.stdout).trim(),
            "adr0096-ok"
        );
        let _ = fs::remove_dir_all(&tmp_dir);
    }
}

#[test]
fn adr0096_i4_gc_sections_and_safe_icf() {
    // Entry `_main` calls `fold_a`, `fold_b` (direct calls only) and takes address of `addr_a`, `addr_b` (ADRP/ADD).
    // `dead_unused` is never referenced.
    let mut main_text = Vec::new();
    let mut main_relocs = Vec::new();
    for callee in ["_fold_a", "_fold_b"] {
        let off = main_text.len();
        main_text.extend_from_slice(&0x9400_0000u32.to_le_bytes()); // BL
        main_relocs.push(NativeReloc {
            offset: off,
            kind: RelocKind::Aarch64Call26,
            target: RelocTarget::Func(callee.to_owned()),
        });
    }
    for addr_fn in ["_addr_a", "_addr_b"] {
        let off = main_text.len();
        main_text.extend_from_slice(&0x9000_0000u32.to_le_bytes()); // ADRP X0, ...
        main_text.extend_from_slice(&0x9100_0000u32.to_le_bytes()); // ADD X0, X0, ...
        main_relocs.push(NativeReloc {
            offset: off,
            kind: RelocKind::Aarch64AdrpAddPage21,
            target: RelocTarget::Func(addr_fn.to_owned()),
        });
    }
    main_text.extend_from_slice(&0xD280_0000u32.to_le_bytes()); // MOVZ X0, #0
    main_text.extend_from_slice(&0xD65F_03C0u32.to_le_bytes()); // RET

    let main_obj = NativeObject {
        text_align: 16,
        text: main_text,
        rodata: Vec::new(),
        data_size: 0,
        symbols: vec![NativeSymbol {
            name: "_main".to_owned(),
            offset: 0,
            is_global: true,
        }],
        relocs: main_relocs,
        extern_imports: vec![
            "_fold_a".to_owned(),
            "_fold_b".to_owned(),
            "_addr_a".to_owned(),
            "_addr_b".to_owned(),
        ],
        entry_offset: Some(0),
    };

    let fold_a = make_arm64_ret_obj("_fold_a", 11, true, false, &[], &[]);
    let fold_b = make_arm64_ret_obj("_fold_b", 11, true, false, &[], &[]);
    let addr_a = make_arm64_ret_obj("_addr_a", 22, true, false, &[], &[]);
    let addr_b = make_arm64_ret_obj("_addr_b", 22, true, false, &[], &[]);
    let dead = make_arm64_ret_obj("_dead_unused", 77, true, false, &[], &[]);

    let inputs = vec![
        LinkInput::InMemory(main_obj),
        LinkInput::InMemory(fold_a),
        LinkInput::InMemory(fold_b),
        LinkInput::InMemory(addr_a),
        LinkInput::InMemory(addr_b),
        LinkInput::InMemory(dead),
    ];

    let cfg_no_opt = LinkConfig {
        format: LinkTargetFormat::MachoArm64,
        output_kind: LinkOutputKind::StaticExecutable,
        entry_symbol: "_main".to_owned(),
        gc_sections: false,
        icf: IcfMode::None,
        library_paths: Vec::new(),
        libraries: Vec::new(),
        syslibroot: None,
    };
    let cfg_gc_icf = LinkConfig {
        gc_sections: true,
        icf: IcfMode::Safe,
        ..cfg_no_opt.clone()
    };

    let res_plain = link_with_stats(&inputs, &cfg_no_opt).expect("plain link must succeed");
    let res_opt = link_with_stats(&inputs, &cfg_gc_icf).expect("gc+icf link must succeed");

    assert!(
        res_opt.sections_kept < res_plain.sections_kept,
        "GC must remove unreachable section: plain={}, opt={}",
        res_plain.sections_kept,
        res_opt.sections_kept
    );
    assert_eq!(
        res_opt.icf_folded, 1,
        "safe ICF must fold only the 2 non-address-taken identical functions (not addr_a/addr_b)"
    );
}

#[test]
fn adr0096_i5_deterministic_link_output() {
    let main_obj = make_arm64_ret_obj("_main", 0, true, true, &[("_helper", 0)], &["_helper"]);
    let helper_obj = make_arm64_ret_obj("_helper", 3, true, false, &[], &[]);
    let inputs = vec![
        LinkInput::InMemory(main_obj),
        LinkInput::InMemory(helper_obj),
    ];

    for format in [LinkTargetFormat::MachoArm64, LinkTargetFormat::Elf64Aarch64] {
        let cfg = LinkConfig {
            format,
            output_kind: LinkOutputKind::StaticExecutable,
            entry_symbol: if format == LinkTargetFormat::MachoArm64 {
                "_main".to_owned()
            } else {
                "_start".to_owned()
            },
            gc_sections: true,
            icf: IcfMode::Safe,
            library_paths: Vec::new(),
            libraries: Vec::new(),
            syslibroot: None,
        };
        let inputs_for_fmt = if format == LinkTargetFormat::MachoArm64 {
            inputs.clone()
        } else {
            vec![
                LinkInput::InMemory(make_arm64_ret_obj(
                    "_start",
                    0,
                    true,
                    true,
                    &[("helper", 0)],
                    &["helper"],
                )),
                LinkInput::InMemory(make_arm64_ret_obj("helper", 3, true, false, &[], &[])),
            ]
        };
        let run1 = link_with_stats(&inputs_for_fmt, &cfg).expect("run 1 must succeed");
        let run2 = link_with_stats(&inputs_for_fmt, &cfg).expect("run 2 must succeed");
        assert_eq!(
            run1.bytes, run2.bytes,
            "link output must be deterministic for {format:?}"
        );
    }
}
