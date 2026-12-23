use mimoid::frontend_ir::{
    FrontendCoreModule, FrontendExpr, FrontendFunc, FrontendValType, MCORE_IR_SCHEMA_VERSION,
    PrimOp, Purity,
};
use mimoid::{CompileOptions, EmitKind, TargetTriple, compile_frontend_core};
use mimoid_native::coff::emit_coff_obj;
use mimoid_native::{
    NativeObject, NativeOsKind, NativeReloc, NativeSymbol, RelocKind, RelocTarget,
};
use std::collections::BTreeSet;

fn le_u16(bytes: &[u8], off: usize) -> u16 {
    u16::from_le_bytes(bytes[off..off + 2].try_into().unwrap())
}

fn le_u32(bytes: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap())
}

fn make_func(name: &str, params: Vec<&str>, body: FrontendExpr) -> FrontendFunc {
    let n = params.len();
    FrontendFunc {
        name: name.to_owned(),
        is_pub: true,
        params: params.into_iter().map(str::to_owned).collect(),
        param_types: vec![FrontendValType::Scalar; n],
        ret_type: FrontendValType::Scalar,
        constraints: vec![],
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: vec![],
        inline_hint: Default::default(),
        body,
    }
}

fn make_module(funcs: Vec<FrontendFunc>) -> FrontendCoreModule {
    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        ctors: vec![],
        builtins: vec![],
        host_effects: vec![],
        source_lang: None,
        funcs,
    }
}

#[test]
fn adr0122_i1_target_triple_all_nine_roundtrip() {
    let all = TargetTriple::all();
    assert_eq!(all.len(), 9, "TargetTriple::all() must return 9 targets");
    let unique: BTreeSet<&str> = all.iter().map(|t| t.as_str()).collect();
    assert_eq!(
        unique.len(),
        9,
        "TargetTriple::all() must have no duplicates"
    );
    for t in all {
        assert_eq!(TargetTriple::parse(t.as_str()), Ok(t));
    }
    assert_eq!(
        TargetTriple::parse("x86_64-pc-windows-gnu"),
        Ok(TargetTriple::X86_64PcWindowsGnu)
    );
    assert_eq!(
        TargetTriple::parse("x86_64-pc-windows-msvc"),
        Ok(TargetTriple::X86_64PcWindowsMsvc)
    );
}

#[test]
fn adr0122_i2_windows_targets_are_native_with_obj_ext() {
    for target in [
        TargetTriple::X86_64PcWindowsGnu,
        TargetTriple::X86_64PcWindowsMsvc,
    ] {
        assert!(target.is_native(), "{target:?} must be native");
        assert_eq!(target.default_extension(), "obj");
    }
}

#[test]
fn adr0122_i3_coff_obj_header_sections_and_relocs() {
    let empty = NativeObject {
        text_align: 16,
        text: vec![],
        rodata: vec![],
        data_size: 0,
        symbols: vec![],
        relocs: vec![],
        extern_imports: vec![],
        entry_offset: None,
    };
    let empty_bytes = emit_coff_obj(&empty, NativeOsKind::WindowsMsvc);
    assert!(empty_bytes.len() >= 20 + 3 * 40);
    assert_eq!(&empty_bytes[0..2], &[0x64, 0x86]);
    assert_eq!(le_u16(&empty_bytes, 2), 3);
    let symtab_off = le_u32(&empty_bytes, 8) as usize;
    let num_syms = le_u32(&empty_bytes, 12) as usize;
    assert!(symtab_off + num_syms * 18 <= empty_bytes.len());

    let populated = NativeObject {
        text_align: 16,
        text: vec![
            0x48, 0x8D, 0x05, 0x00, 0x00, 0x00, 0x00, // lea rax, [rip + rodata]
            0xE8, 0x00, 0x00, 0x00, 0x00, // call ExitProcess
            0xC3, // ret
        ],
        rodata: b"hello\0".to_vec(),
        data_size: 64,
        symbols: vec![
            NativeSymbol {
                name: "local_helper".to_owned(),
                offset: 0,
                is_global: false,
            },
            NativeSymbol {
                name: "very_long_global_symbol_name_for_coff_strtab".to_owned(),
                offset: 0,
                is_global: true,
            },
        ],
        relocs: vec![
            NativeReloc {
                offset: 3,
                kind: RelocKind::X86LeaRipRel32,
                target: RelocTarget::Rodata(0),
            },
            NativeReloc {
                offset: 8,
                kind: RelocKind::X86CallRel32,
                target: RelocTarget::Func("ExitProcess".to_owned()),
            },
        ],
        extern_imports: vec!["ExitProcess".to_owned()],
        entry_offset: Some(0),
    };

    for os in [NativeOsKind::WindowsGnu, NativeOsKind::WindowsMsvc] {
        let bytes = emit_coff_obj(&populated, os);
        assert_eq!(&bytes[0..2], &[0x64, 0x86]);
        let nsec = le_u16(&bytes, 2) as usize;
        assert_eq!(nsec, 3);
        let sym_ptr = le_u32(&bytes, 8) as usize;
        let nsyms = le_u32(&bytes, 12) as usize;
        assert!(sym_ptr + nsyms * 18 < bytes.len());
        let strtab_size = le_u32(&bytes, sym_ptr + nsyms * 18) as usize;
        assert_eq!(sym_ptr + nsyms * 18 + strtab_size, bytes.len());

        let text_hdr = 20;
        let text_raw_sz = le_u32(&bytes, text_hdr + 16) as usize;
        let text_raw_ptr = le_u32(&bytes, text_hdr + 20) as usize;
        let text_reloc_ptr = le_u32(&bytes, text_hdr + 24) as usize;
        let text_nreloc = le_u16(&bytes, text_hdr + 32) as usize;
        assert_eq!(text_raw_sz, populated.text.len());
        assert!(text_raw_ptr + text_raw_sz <= bytes.len());
        assert_eq!(text_nreloc, 2);
        assert!(text_reloc_ptr + text_nreloc * 10 <= bytes.len());
        for i in 0..text_nreloc {
            let r_off = text_reloc_ptr + i * 10;
            let r_type = le_u16(&bytes, r_off + 8);
            assert_eq!(r_type, 0x0004, "expected IMAGE_REL_AMD64_REL32");
        }
    }
}

#[test]
fn adr0122_i4_i5_win64_abi_shadow_space_alignment_and_callee_saved() {
    let add = |lhs: FrontendExpr, rhs: FrontendExpr| FrontendExpr::Prim {
        op: PrimOp::Add,
        args: vec![lhs, rhs],
    };
    let module = make_module(vec![
        make_func(
            "sum6",
            vec!["a", "b", "c", "d", "e", "f"],
            add(
                FrontendExpr::Var("a".to_owned()),
                add(
                    FrontendExpr::Var("e".to_owned()),
                    FrontendExpr::Var("f".to_owned()),
                ),
            ),
        ),
        make_func(
            "main",
            vec![],
            FrontendExpr::Let {
                name: "x".to_owned(),
                value: Box::new(FrontendExpr::IntLit(10)),
                purity: Some(Purity::TotalPure),
                body: Box::new(FrontendExpr::Let {
                    name: "y".to_owned(),
                    value: Box::new(FrontendExpr::IntLit(20)),
                    purity: Some(Purity::TotalPure),
                    body: Box::new(FrontendExpr::Let {
                        name: "z".to_owned(),
                        value: Box::new(FrontendExpr::App {
                            func: "sum6".to_owned(),
                            args: vec![
                                FrontendExpr::IntLit(1),
                                FrontendExpr::IntLit(2),
                                FrontendExpr::IntLit(3),
                                FrontendExpr::IntLit(4),
                                FrontendExpr::IntLit(5),
                                FrontendExpr::IntLit(6),
                            ],
                            is_tail: false,
                        }),
                        purity: Some(Purity::TotalPure),
                        body: Box::new(add(
                            FrontendExpr::Var("x".to_owned()),
                            add(
                                FrontendExpr::Var("y".to_owned()),
                                FrontendExpr::Var("z".to_owned()),
                            ),
                        )),
                    }),
                }),
            },
        ),
    ]);

    for target in [
        TargetTriple::X86_64PcWindowsGnu,
        TargetTriple::X86_64PcWindowsMsvc,
    ] {
        let out = compile_frontend_core(
            &module,
            &CompileOptions {
                target,
                emit: EmitKind::Obj,
                optimize: false,
                ..CompileOptions::default()
            },
        )
        .expect("compile Win64 Obj");

        assert_eq!(&out.artifact[0..2], &[0x64, 0x86]);
        let text_raw_sz = le_u32(&out.artifact, 20 + 16) as usize;
        let text_raw_ptr = le_u32(&out.artifact, 20 + 20) as usize;
        let text = &out.artifact[text_raw_ptr..text_raw_ptr + text_raw_sz];

        let mut found_sub_rsp = false;
        for w in text.windows(7) {
            if w[0..3] == [0x48, 0x81, 0xEC] {
                let imm = u32::from_le_bytes(w[3..7].try_into().unwrap());
                assert_eq!(imm % 16, 0, "Win64 frame size {imm} must be 16B aligned");
                assert!(
                    imm >= 32,
                    "Win64 frame size {imm} must include >= 32B shadow space"
                );
                found_sub_rsp = true;
            }
        }
        assert!(
            found_sub_rsp,
            "expected prologue sub rsp, imm32 in Win64 .text"
        );

        // Incoming 5th arg loaded from [rbp + 48] (disp32 = 0x30)
        let has_rbp_plus_48 = text.windows(4).any(|w| w == 48i32.to_le_bytes());
        assert!(
            has_rbp_plus_48,
            "expected incoming 5th arg load from [rbp + 48]"
        );

        // Outgoing 5th arg stored to [rsp + 32] (disp32 = 0x20)
        let has_rsp_plus_32 = text.windows(8).any(|w| {
            matches!(w[0], 0x48 | 0x4C)
                && w[1] == 0x89
                && (w[2] & 0xC7) == 0x84
                && w[3] == 0x24
                && w[4..8] == 32i32.to_le_bytes()
        });
        assert!(
            has_rsp_plus_32,
            "expected outgoing 5th arg store at [rsp + 32]"
        );
    }
}

#[test]
fn adr0122_i6_windows_staticlib_ar_archive() {
    let module = make_module(vec![make_func("answer", vec![], FrontendExpr::IntLit(42))]);
    for target in [
        TargetTriple::X86_64PcWindowsGnu,
        TargetTriple::X86_64PcWindowsMsvc,
    ] {
        let out = compile_frontend_core(
            &module,
            &CompileOptions {
                target,
                emit: EmitKind::StaticLib,
                ..CompileOptions::default()
            },
        )
        .expect("compile Windows StaticLib");
        assert!(out.artifact.starts_with(b"!<arch>\n"));
        assert!(
            out.artifact
                .windows(b"/               ".len())
                .any(|w| w == b"/               "),
            "missing GNU ar global symbol table '/'"
        );
        assert!(
            out.artifact
                .windows(b"mimoid_mod.obj/ ".len())
                .any(|w| w == b"mimoid_mod.obj/ "),
            "missing 'mimoid_mod.obj/' archive member"
        );
    }
}

#[cfg(target_os = "windows")]
#[test]
fn adr0122_a4_windows_native_execution_smoke() {
    let module = make_module(vec![make_func("main", vec![], FrontendExpr::IntLit(42))]);
    let target = if cfg!(target_env = "gnu") {
        TargetTriple::X86_64PcWindowsGnu
    } else {
        TargetTriple::X86_64PcWindowsMsvc
    };
    let out = compile_frontend_core(
        &module,
        &CompileOptions {
            target,
            emit: EmitKind::Exe,
            ..CompileOptions::default()
        },
    )
    .expect("compile Windows native exe");
    let exe_path =
        std::env::temp_dir().join(format!("mimoid_adr0122_a4_{}.exe", std::process::id()));
    std::fs::write(&exe_path, &out.artifact).expect("write exe");
    let run = std::process::Command::new(&exe_path)
        .output()
        .expect("run Windows native exe");
    let _ = std::fs::remove_file(&exe_path);
    assert!(
        run.status.success(),
        "Windows exe failed with {:?}: {}",
        run.status,
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "42");
}
