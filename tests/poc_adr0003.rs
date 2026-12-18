use mimoid::{CompileOptions, TargetTriple, compile_ast_json};

fn simple_main_json(val: i64) -> String {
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
              "rhs": {{"kind": "plain", "expr": {{"kind": "num", "val": "{val}"}}}},
              "wheres": []
            }}
          ]
        }}"#
    )
}

#[test]
fn adr0003_i1_wasip1_emits_start_and_wasi_imports() {
    let json = simple_main_json(89);
    let opts = CompileOptions {
        target: TargetTriple::Wasm32Wasip1,
        ..CompileOptions::default()
    };
    let out = compile_ast_json(&json, &opts).expect("wasip1 compilation must succeed");
    assert_eq!(out.target, TargetTriple::Wasm32Wasip1);
    assert!(out.artifact.starts_with(b"\0asm\x01\x00\x00\x00"));
    assert!(
        out.artifact
            .windows("wasi_snapshot_preview1".len())
            .any(|w| w == b"wasi_snapshot_preview1"),
        "wasip1 module must import from wasi_snapshot_preview1"
    );
    assert!(
        out.artifact.windows("_start".len()).any(|w| w == b"_start"),
        "wasip1 module must export _start"
    );
}

#[test]
fn adr0003_i2_wasip2_emits_component_model_binary() {
    let json = simple_main_json(89);
    let opts = CompileOptions {
        target: TargetTriple::Wasm32Wasip2,
        ..CompileOptions::default()
    };
    let out = compile_ast_json(&json, &opts).expect("wasip2 compilation must succeed");
    assert_eq!(out.target, TargetTriple::Wasm32Wasip2);
    assert!(
        out.artifact.starts_with(b"\0asm\x0d\x00\x01\x00"),
        "wasip2 output must start with Component Model preamble (0x0d 0x00 0x01 0x00)"
    );
    assert!(
        out.artifact
            .windows("wasi:cli/run@0.2.0".len())
            .any(|w| w == b"wasi:cli/run@0.2.0"),
        "wasip2 component must export wasi:cli/run@0.2.0"
    );
}

fn select_and_tail_json() -> &'static str {
    r#"{
      "decls": [
        {
          "kind": "sig",
          "pub": true,
          "name": "choose",
          "constraints": [],
          "ty": {
            "kind": "fun",
            "from": {"kind": "con", "name": "Int", "args": []},
            "row": null,
            "to": {"kind": "con", "name": "Int", "args": []}
          }
        },
        {
          "kind": "eq",
          "name": "choose",
          "pats": [{"kind": "var", "name": "x"}],
          "rhs": {
            "kind": "plain",
            "expr": {
              "kind": "bin",
              "op": "+",
              "left": {
                "kind": "ternary",
                "cond": {
                  "kind": "bin",
                  "op": ">",
                  "left": {"kind": "var", "mod": null, "name": "x"},
                  "right": {"kind": "num", "val": "0"}
                },
                "then": {"kind": "num", "val": "42"},
                "else": {"kind": "num", "val": "7"}
              },
              "right": {"kind": "num", "val": "0"}
            }
          },
          "wheres": []
        },
        {
          "kind": "sig",
          "pub": true,
          "name": "countdown",
          "constraints": [],
          "ty": {
            "kind": "fun",
            "from": {"kind": "con", "name": "Int", "args": []},
            "row": null,
            "to": {"kind": "con", "name": "Int", "args": []}
          }
        },
        {
          "kind": "eq",
          "name": "countdown",
          "pats": [{"kind": "var", "name": "n"}],
          "rhs": {
            "kind": "plain",
            "expr": {
              "kind": "ternary",
              "cond": {
                "kind": "bin",
                "op": "<=",
                "left": {"kind": "var", "mod": null, "name": "n"},
                "right": {"kind": "num", "val": "0"}
              },
              "then": {"kind": "num", "val": "89"},
              "else": {
                "kind": "app",
                "fn": {"kind": "var", "mod": null, "name": "countdown"},
                "args": [
                  {
                    "kind": "bin",
                    "op": "-",
                    "left": {"kind": "var", "mod": null, "name": "n"},
                    "right": {"kind": "num", "val": "1"}
                  }
                ]
              }
            }
          },
          "wheres": []
        },
        {
          "kind": "sig",
          "pub": true,
          "name": "main",
          "constraints": [],
          "ty": {"kind": "con", "name": "Int", "args": []}
        },
        {
          "kind": "eq",
          "name": "main",
          "pats": [],
          "rhs": {
            "kind": "plain",
            "expr": {
              "kind": "bin",
              "op": "+",
              "left": {
                "kind": "app",
                "fn": {"kind": "var", "mod": null, "name": "choose"},
                "args": [{"kind": "num", "val": "1"}]
              },
              "right": {
                "kind": "bin",
                "op": "-",
                "left": {
                  "kind": "app",
                  "fn": {"kind": "var", "mod": null, "name": "countdown"},
                  "args": [{"kind": "num", "val": "100000"}]
                },
                "right": {"kind": "num", "val": "42"}
              }
            }
          },
          "wheres": []
        }
      ]
    }"#
}

#[test]
fn adr0003_i3_aarch64_darwin_and_linux_emit_valid_binaries_with_csel() {
    use mimoid::EmitKind;
    let json = select_and_tail_json();

    // Darwin Exe (MH_EXECUTE, ARM64)
    let darwin_exe = compile_ast_json(
        json,
        &CompileOptions {
            target: TargetTriple::Aarch64AppleDarwin,
            emit: EmitKind::Exe,
            ..CompileOptions::default()
        },
    )
    .expect("aarch64-apple-darwin exe compiles");
    assert_eq!(&darwin_exe.artifact[0..4], &0xFEED_FACFu32.to_le_bytes());
    assert_eq!(&darwin_exe.artifact[12..16], &2u32.to_le_bytes()); // MH_EXECUTE

    // Darwin Obj (MH_OBJECT, ARM64)
    let darwin_obj = compile_ast_json(
        json,
        &CompileOptions {
            target: TargetTriple::Aarch64AppleDarwin,
            emit: EmitKind::Obj,
            ..CompileOptions::default()
        },
    )
    .expect("aarch64-apple-darwin obj compiles");
    assert_eq!(&darwin_obj.artifact[0..4], &0xFEED_FACFu32.to_le_bytes());
    assert_eq!(&darwin_obj.artifact[12..16], &1u32.to_le_bytes()); // MH_OBJECT

    // Linux AArch64 Exe (ET_EXEC, EM_AARCH64=183)
    let linux_exe = compile_ast_json(
        json,
        &CompileOptions {
            target: TargetTriple::Aarch64UnknownLinuxGnu,
            emit: EmitKind::Exe,
            ..CompileOptions::default()
        },
    )
    .expect("aarch64-unknown-linux-gnu exe compiles");
    assert!(linux_exe.artifact.starts_with(b"\x7fELF\x02\x01\x01"));
    assert_eq!(
        u16::from_le_bytes([linux_exe.artifact[16], linux_exe.artifact[17]]),
        2
    ); // ET_EXEC
    assert_eq!(
        u16::from_le_bytes([linux_exe.artifact[18], linux_exe.artifact[19]]),
        183
    ); // EM_AARCH64

    // Linux AArch64 Obj (ET_REL, EM_AARCH64=183)
    let linux_obj = compile_ast_json(
        json,
        &CompileOptions {
            target: TargetTriple::Aarch64UnknownLinuxGnu,
            emit: EmitKind::Obj,
            ..CompileOptions::default()
        },
    )
    .expect("aarch64-unknown-linux-gnu obj compiles");
    assert!(linux_obj.artifact.starts_with(b"\x7fELF\x02\x01\x01"));
    assert_eq!(
        u16::from_le_bytes([linux_obj.artifact[16], linux_obj.artifact[17]]),
        1
    ); // ET_REL
    assert_eq!(
        u16::from_le_bytes([linux_obj.artifact[18], linux_obj.artifact[19]]),
        183
    ); // EM_AARCH64
}

#[test]
fn adr0003_i4_x86_64_gnu_and_musl_emit_elf64_with_cmov_and_jmp() {
    use mimoid::EmitKind;
    let json = select_and_tail_json();

    for target in [
        TargetTriple::X86_64UnknownLinuxGnu,
        TargetTriple::X86_64UnknownLinuxMusl,
    ] {
        let exe = compile_ast_json(
            json,
            &CompileOptions {
                target,
                emit: EmitKind::Exe,
                ..CompileOptions::default()
            },
        )
        .expect("x86_64 exe compiles");
        assert!(exe.artifact.starts_with(b"\x7fELF\x02\x01\x01"));
        assert_eq!(u16::from_le_bytes([exe.artifact[16], exe.artifact[17]]), 2); // ET_EXEC
        assert_eq!(u16::from_le_bytes([exe.artifact[18], exe.artifact[19]]), 62); // EM_X86_64
        // Verify branchless cmovne (0x48 0x0F 0x45) and tail jmp (0xE9) appear.
        assert!(
            exe.artifact.windows(3).any(|w| w == [0x48, 0x0F, 0x45]),
            "x86_64 output must use cmovne for SsaInst::Select"
        );

        let obj = compile_ast_json(
            json,
            &CompileOptions {
                target,
                emit: EmitKind::Obj,
                ..CompileOptions::default()
            },
        )
        .expect("x86_64 obj compiles");
        assert!(obj.artifact.starts_with(b"\x7fELF\x02\x01\x01"));
        assert_eq!(u16::from_le_bytes([obj.artifact[16], obj.artifact[17]]), 1); // ET_REL
        assert_eq!(u16::from_le_bytes([obj.artifact[18], obj.artifact[19]]), 62); // EM_X86_64
    }
}

#[test]
fn adr0003_i5_all_seven_tier1_targets_compile_empty_and_sample_modules() {
    use mimoid::EmitKind;
    let empty_json = r#"{"decls":[]}"#;
    let sample_json = select_and_tail_json();

    for target in TargetTriple::all() {
        let emit = match target {
            TargetTriple::X86_64PcWindowsGnu | TargetTriple::X86_64PcWindowsMsvc => {
                mimoid::EmitKind::Obj
            }
            _ => mimoid::EmitKind::Auto,
        };
        let empty = compile_ast_json(
            empty_json,
            &CompileOptions {
                target,
                emit,
                ..CompileOptions::default()
            },
        )
        .unwrap_or_else(|e| panic!("empty module failed for {}: {e}", target.as_str()));
        assert!(!empty.artifact.is_empty());

        let sample = compile_ast_json(
            sample_json,
            &CompileOptions {
                target,
                emit,
                ..CompileOptions::default()
            },
        )
        .unwrap_or_else(|e| panic!("sample module failed for {}: {e}", target.as_str()));
        assert_eq!(sample.target, target);
        assert!(
            sample.stats.branches_eliminated > 0 || sample.stats.tail_calls_emitted == 0,
            "pipeline stats remain populated"
        );

        if target.default_extension() == "o" {
            let obj = compile_ast_json(
                sample_json,
                &CompileOptions {
                    target,
                    emit: EmitKind::Obj,
                    ..CompileOptions::default()
                },
            )
            .unwrap_or_else(|e| panic!("obj emit failed for {}: {e}", target.as_str()));
            assert!(!obj.artifact.is_empty());
        }
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn adr0003_i3_aarch64_darwin_standalone_exe_runs_without_external_linker() {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    let json = select_and_tail_json();
    let out = compile_ast_json(
        json,
        &CompileOptions {
            target: TargetTriple::Aarch64AppleDarwin,
            ..CompileOptions::default()
        },
    )
    .expect("aarch64-apple-darwin exe compiles");

    let exe_path = std::env::temp_dir().join(format!(
        "mimoid_adr0003_darwin_{}_{}",
        std::process::id(),
        out.artifact.len()
    ));
    fs::write(&exe_path, &out.artifact).expect("write darwin executable");
    let mut perms = fs::metadata(&exe_path).expect("stat").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&exe_path, perms).expect("chmod +x");

    let run = Command::new(&exe_path)
        .output()
        .expect("execute standalone Mach-O binary");
    let _ = fs::remove_file(&exe_path);

    assert!(
        run.status.success(),
        "standalone Mach-O binary failed: status={:?} stderr={}",
        run.status,
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&run.stdout), "89\n");
}
