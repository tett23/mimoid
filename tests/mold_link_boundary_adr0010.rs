use mimoid::{CompileOptions, EmitKind, TargetTriple, compile_ast_json};
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::OnceLock;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn mimoid_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_mimoid"))
}

fn ensure_mimoid_link_bin() -> PathBuf {
    static LINK_BIN: OnceLock<PathBuf> = OnceLock::new();
    LINK_BIN
        .get_or_init(|| {
            let root = repo_root();
            let manifest = root.join("linker/Cargo.toml");
            assert!(
                manifest.is_file(),
                "linker/Cargo.toml must exist at {}",
                manifest.display()
            );
            let lockfile = root.join("linker/Cargo.lock");
            assert!(
                lockfile.is_file(),
                "linker/Cargo.lock must exist at {}",
                lockfile.display()
            );

            let mut cmd = Command::new("cargo");
            cmd.arg("build")
                .arg("--manifest-path")
                .arg(&manifest)
                .arg("--locked");
            let out = cmd.output().expect("spawn cargo build for linker");
            assert!(
                out.status.success(),
                "cargo build --manifest-path linker/Cargo.toml --locked failed:\nstdout:\n{}\nstderr:\n{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );

            let target_dir = std::env::var_os("CARGO_TARGET_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| root.join("linker/target"));
            let bin_name = if cfg!(windows) {
                "mimoid-link.exe"
            } else {
                "mimoid-link"
            };
            let bin = target_dir.join("debug").join(bin_name);
            assert!(
                bin.is_file(),
                "expected built mimoid-link binary at {}",
                bin.display()
            );
            bin
        })
        .clone()
}

fn temp_file(name: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "mimoid_adr0010_{}_{}_{}",
        std::process::id(),
        seq,
        name
    ))
}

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

fn run_mimoid(args: &[&str], envs: &[(&str, Option<&str>)]) -> Output {
    let mut cmd = Command::new(mimoid_bin());
    cmd.args(args);
    for (k, v) in envs {
        match v {
            Some(val) => {
                cmd.env(k, val);
            }
            None => {
                cmd.env_remove(k);
            }
        }
    }
    cmd.output().expect("execute mimoid binary")
}

#[test]
fn adr0010_i1_zero_dependencies_and_internal_default_unchanged() {
    let root = repo_root();
    let cargo_toml = fs::read_to_string(root.join("Cargo.toml")).expect("read root Cargo.toml");
    let deps_section = cargo_toml
        .split("[dependencies]")
        .nth(1)
        .expect("root Cargo.toml must have [dependencies]");
    let ext_deps: Vec<&str> = deps_section
        .lines()
        .take_while(|l| !l.trim_start().starts_with('['))
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.contains("path = \"crates/"))
        .collect();
    assert!(
        ext_deps.is_empty(),
        "root Cargo.toml [dependencies] must have no external dependencies: {ext_deps:?}"
    );

    let lib_rs = fs::read_to_string(root.join("src/lib.rs")).expect("read src/lib.rs");
    assert!(
        !lib_rs.contains("std::process") && !lib_rs.contains("Command"),
        "src/lib.rs must stay pure without subprocess invocation"
    );

    let json_path = temp_file("i1_main.json");
    fs::write(&json_path, simple_main_json(42)).expect("write temp json");

    for target in TargetTriple::all() {
        if matches!(
            target,
            TargetTriple::X86_64PcWindowsGnu | TargetTriple::X86_64PcWindowsMsvc
        ) {
            continue;
        }
        let out_default = temp_file(&format!("i1_default_{}", target.as_str()));
        let out_explicit = temp_file(&format!("i1_internal_{}", target.as_str()));

        let res_default = run_mimoid(
            &[
                "compile",
                json_path.to_str().unwrap(),
                "-o",
                out_default.to_str().unwrap(),
                "--target",
                target.as_str(),
            ],
            &[
                ("MIMOID_LINK_BIN", Some("/nonexistent/mimoid-link")),
                ("PATH", Some("")),
            ],
        );
        assert!(
            res_default.status.success(),
            "default compile failed for {}: {}",
            target.as_str(),
            String::from_utf8_lossy(&res_default.stderr)
        );

        let res_explicit = run_mimoid(
            &[
                "compile",
                json_path.to_str().unwrap(),
                "-o",
                out_explicit.to_str().unwrap(),
                "--target",
                target.as_str(),
                "--linker",
                "internal",
            ],
            &[
                ("MIMOID_LINK_BIN", Some("/nonexistent/mimoid-link")),
                ("PATH", Some("")),
            ],
        );
        assert!(
            res_explicit.status.success(),
            "--linker internal compile failed for {}: {}",
            target.as_str(),
            String::from_utf8_lossy(&res_explicit.stderr)
        );

        let bytes_default = fs::read(&out_default).expect("read default output");
        let bytes_explicit = fs::read(&out_explicit).expect("read internal output");
        assert!(!bytes_default.is_empty());
        assert_eq!(bytes_default, bytes_explicit);

        let _ = fs::remove_file(&out_default);
        let _ = fs::remove_file(&out_explicit);
    }

    let _ = fs::remove_file(&json_path);
}

#[test]
fn adr0010_i2_mimoid_link_manifest_lockfile_and_no_fork_dispatch() {
    let root = repo_root();
    let manifest =
        fs::read_to_string(root.join("linker/Cargo.toml")).expect("linker/Cargo.toml must exist");
    assert!(manifest.contains("name = \"mimoid-link\""));
    assert!(manifest.contains("edition = \"2024\""));
    assert!(manifest.contains("license = \"MIT\""));
    assert!(manifest.contains("https://github.com/rui314/mold"));
    assert!(manifest.contains("84882dcf3a014be860bdbb0bacf01c02477f4825"));
    assert!(
        !manifest.contains("path ="),
        "linker/Cargo.toml must not use local path dependencies"
    );
    for dep in [
        "mold-elf",
        "mold-elf-arm64",
        "mold-elf-x86_64",
        "mold-macho",
        "mold-macho-arm64",
        "mold-macho-x86_64",
    ] {
        assert!(
            manifest.contains(dep),
            "linker/Cargo.toml missing dependency {dep}"
        );
    }

    let lockfile =
        fs::read_to_string(root.join("linker/Cargo.lock")).expect("linker/Cargo.lock must exist");
    assert!(lockfile.contains("84882dcf3a014be860bdbb0bacf01c02477f4825"));

    let linker_lib =
        fs::read_to_string(root.join("linker/src/lib.rs")).expect("linker/src/lib.rs must exist");
    assert!(linker_lib.contains("MOLD_NO_FORK"));
    assert!(linker_lib.contains("--no-fork"));

    let link_bin = ensure_mimoid_link_bin();

    let workloads_json =
        fs::read_to_string(root.join("benchmarks/workloads.json")).expect("read workloads.json");
    let obj_out = compile_ast_json(
        &workloads_json,
        &CompileOptions {
            target: TargetTriple::X86_64UnknownLinuxMusl,
            emit: EmitKind::Obj,
            ..CompileOptions::default()
        },
    )
    .expect("emit x86_64 musl obj");
    let obj_path = temp_file("i2_workloads.o");
    let exe_path = temp_file("i2_workloads.elf");
    fs::write(&obj_path, &obj_out.artifact).expect("write obj");

    let run = Command::new(&link_bin)
        .env_remove("MOLD_NO_FORK")
        .args([
            "--target",
            "x86_64-unknown-linux-musl",
            "-o",
            exe_path.to_str().unwrap(),
            obj_path.to_str().unwrap(),
            "--linker-arg",
            "-e",
            "--linker-arg",
            "run_sum_loop",
        ])
        .output()
        .expect("run mimoid-link without MOLD_NO_FORK");

    assert!(
        run.status.success(),
        "mimoid-link ELF link failed: status={:?} stderr={}",
        run.status,
        String::from_utf8_lossy(&run.stderr)
    );
    let elf_bytes = fs::read(&exe_path).expect("read linked elf");
    assert!(elf_bytes.starts_with(b"\x7fELF\x02\x01\x01"));

    let _ = fs::remove_file(&obj_path);
    let _ = fs::remove_file(&exe_path);
}

#[test]
fn adr0010_i3_subprocess_isolation_survives_consecutive_link_failures() {
    let link_bin = ensure_mimoid_link_bin();
    let root = repo_root();
    let workloads_json =
        fs::read_to_string(root.join("benchmarks/workloads.json")).expect("read workloads.json");
    let json_path = temp_file("i3_workloads.json");
    fs::write(&json_path, &workloads_json).expect("write json");

    let bad_obj = temp_file("i3_bad.o");
    fs::write(&bad_obj, b"NOT_AN_OBJECT_FILE").expect("write corrupt obj");

    // 1st failure: corrupt object file
    let out1 = temp_file("i3_out1");
    let res1 = run_mimoid(
        &[
            "compile",
            json_path.to_str().unwrap(),
            "-o",
            out1.to_str().unwrap(),
            "--target",
            "x86_64-unknown-linux-musl",
            "--linker",
            "mold",
            "--mimoid-link",
            link_bin.to_str().unwrap(),
            "--link-input",
            bad_obj.to_str().unwrap(),
        ],
        &[],
    );
    assert!(!res1.status.success(), "1st corrupt link must fail");
    assert!(
        !res1.stderr.is_empty(),
        "1st failed link must surface stderr"
    );

    // 2nd failure: unresolved intentional external symbol
    let undef_obj = temp_file("i3_undef.o");
    {
        use mimoid::native::{NativeObject, NativeReloc, NativeSymbol, RelocKind, RelocTarget};
        let obj = NativeObject {
            text_align: 16,
            text: vec![0xE8, 0x00, 0x00, 0x00, 0x00, 0xC3], // call rel32; ret
            rodata: Vec::new(),
            data_size: 0,
            symbols: vec![NativeSymbol {
                name: "adr0010_i3_caller".to_owned(),
                offset: 0,
                is_global: true,
            }],
            relocs: vec![NativeReloc {
                offset: 1,
                kind: RelocKind::X86CallRel32,
                target: RelocTarget::Func("adr0010_intentional_undefined_sym".to_owned()),
            }],
            extern_imports: vec!["adr0010_intentional_undefined_sym".to_owned()],
            entry_offset: None,
        };
        let elf = mimoid::native::elf::emit_elf_obj(
            &obj,
            mimoid::native::elf::ElfMachine::X86_64,
            mimoid::native::NativeOsKind::LinuxMusl,
        );
        fs::write(&undef_obj, &elf).expect("write undef obj");
    }
    let out2 = temp_file("i3_out2");
    let res2 = run_mimoid(
        &[
            "compile",
            json_path.to_str().unwrap(),
            "-o",
            out2.to_str().unwrap(),
            "--target",
            "x86_64-unknown-linux-musl",
            "--linker",
            "mold",
            "--mimoid-link",
            link_bin.to_str().unwrap(),
            "--link-input",
            undef_obj.to_str().unwrap(),
            "--link-arg",
            "-e",
            "--link-arg",
            "run_sum_loop",
        ],
        &[],
    );
    let _ = fs::remove_file(&undef_obj);
    assert!(
        !res2.status.success(),
        "2nd unresolved symbol link must fail"
    );
    assert!(
        !res2.stderr.is_empty(),
        "2nd failed link must surface stderr"
    );

    // 3rd run: valid link must succeed without interference from previous HAS_ERROR or rayon state
    let out3 = temp_file("i3_out3");
    let res3 = run_mimoid(
        &[
            "compile",
            json_path.to_str().unwrap(),
            "-o",
            out3.to_str().unwrap(),
            "--target",
            "x86_64-unknown-linux-musl",
            "--linker",
            "mold",
            "--mimoid-link",
            link_bin.to_str().unwrap(),
            "--link-arg",
            "-e",
            "--link-arg",
            "run_sum_loop",
        ],
        &[],
    );
    assert!(
        res3.status.success(),
        "3rd valid link must succeed after prior failures: {}",
        String::from_utf8_lossy(&res3.stderr)
    );
    let bytes3 = fs::read(&out3).expect("read 3rd output");
    assert!(bytes3.starts_with(b"\x7fELF\x02\x01\x01"));

    // Verify no stale temporary .o files were left alongside output
    let parent = out3.parent().unwrap();
    let prefix = format!("{}.", out3.file_name().unwrap().to_string_lossy());
    let leftovers: Vec<_> = fs::read_dir(parent)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            name.starts_with(&prefix) && name.ends_with(".o")
        })
        .collect();
    assert!(
        leftovers.is_empty(),
        "temporary object files leaked: {leftovers:?}"
    );

    let _ = fs::remove_file(&json_path);
    let _ = fs::remove_file(&bad_obj);
    let _ = fs::remove_file(&out1);
    let _ = fs::remove_file(&out2);
    let _ = fs::remove_file(&out3);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn adr0010_i4_aarch64_darwin_workloads_and_driver_c_link_and_run() {
    let link_bin = ensure_mimoid_link_bin();
    let root = repo_root();

    let sdk_out = Command::new("xcrun")
        .arg("--show-sdk-path")
        .output()
        .expect("run xcrun --show-sdk-path");
    assert!(sdk_out.status.success(), "xcrun --show-sdk-path failed");
    let sdk_path = String::from_utf8(sdk_out.stdout)
        .expect("utf8 sdk path")
        .trim()
        .to_owned();
    assert!(
        std::path::Path::new(&sdk_path).is_dir(),
        "SDK path missing: {sdk_path}"
    );

    let driver_o = temp_file("i4_driver.o");
    let cc_out = Command::new("cc")
        .args([
            "-c",
            "-O2",
            root.join("benchmarks/driver.c").to_str().unwrap(),
            "-o",
            driver_o.to_str().unwrap(),
        ])
        .output()
        .expect("compile benchmarks/driver.c");
    assert!(
        cc_out.status.success(),
        "cc driver.c failed: {}",
        String::from_utf8_lossy(&cc_out.stderr)
    );

    let exe_out = temp_file("i4_workloads_bench");
    let workloads_json = root.join("benchmarks/workloads.json");
    let link_res = run_mimoid(
        &[
            "compile",
            workloads_json.to_str().unwrap(),
            "-o",
            exe_out.to_str().unwrap(),
            "--target",
            "aarch64-apple-darwin",
            "--linker",
            "mold",
            "--mimoid-link",
            link_bin.to_str().unwrap(),
            "--link-input",
            driver_o.to_str().unwrap(),
            "--link-arg",
            "-syslibroot",
            "--link-arg",
            &sdk_path,
            "--link-arg",
            "-lSystem",
        ],
        &[],
    );
    assert!(
        link_res.status.success(),
        "mimoid --linker mold failed on darwin workloads: {}",
        String::from_utf8_lossy(&link_res.stderr)
    );

    let bin_bytes = fs::read(&exe_out).expect("read linked macho executable");
    assert_eq!(
        &bin_bytes[0..4],
        &0xFEED_FACFu32.to_le_bytes(),
        "output must be 64-bit Mach-O"
    );
    assert_eq!(
        u32::from_le_bytes([bin_bytes[12], bin_bytes[13], bin_bytes[14], bin_bytes[15]]),
        2,
        "output must be MH_EXECUTE"
    );

    let run = Command::new(&exe_out)
        .arg("--quick")
        .output()
        .expect("execute mold-linked Mach-O benchmark");
    assert!(
        run.status.success(),
        "mold-linked benchmark failed: status={:?} stderr={}",
        run.status,
        String::from_utf8_lossy(&run.stderr)
    );
    let stdout = String::from_utf8_lossy(&run.stdout);
    for expected in [
        "NATIVE sum_loop       result=50005000",
        "NATIVE licm_loop      result=18350000",
        "NATIVE tree_fbip      result=18432",
        "NATIVE non_tail       result=100",
        "NATIVE lazy_unused    result=1001",
        "NATIVE list_fbip      result=505500",
    ] {
        assert!(
            stdout.contains(expected),
            "expected '{expected}' in stdout:\n{stdout}"
        );
    }

    let _ = fs::remove_file(&driver_o);
    let _ = fs::remove_file(&exe_out);
}

#[test]
fn adr0010_i5_cross_elf64_link_and_cli_rejection_boundaries() {
    let link_bin = ensure_mimoid_link_bin();
    let root = repo_root();
    let workloads_json = root.join("benchmarks/workloads.json");

    // 1. Cross-link x86_64-unknown-linux-musl via MIMOID_LINK_BIN env resolution
    let elf_x64 = temp_file("i5_x64_musl.elf");
    let res_x64 = run_mimoid(
        &[
            "compile",
            workloads_json.to_str().unwrap(),
            "-o",
            elf_x64.to_str().unwrap(),
            "--target",
            "x86_64-unknown-linux-musl",
            "--linker",
            "mold",
            "--link-arg",
            "-e",
            "--link-arg",
            "run_sum_loop",
        ],
        &[("MIMOID_LINK_BIN", Some(link_bin.to_str().unwrap()))],
    );
    assert!(
        res_x64.status.success(),
        "x86_64-unknown-linux-musl mold link failed: {}",
        String::from_utf8_lossy(&res_x64.stderr)
    );
    let x64_bytes = fs::read(&elf_x64).expect("read x64 elf");
    assert!(x64_bytes.starts_with(b"\x7fELF\x02\x01\x01"));
    assert_eq!(u16::from_le_bytes([x64_bytes[16], x64_bytes[17]]), 2); // ET_EXEC
    assert_eq!(u16::from_le_bytes([x64_bytes[18], x64_bytes[19]]), 62); // EM_X86_64

    if Command::new("objdump")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        let objdump_out = Command::new("objdump")
            .args(["-f", elf_x64.to_str().unwrap()])
            .output()
            .expect("run objdump -f");
        assert!(
            objdump_out.status.success(),
            "objdump -f failed: {}",
            String::from_utf8_lossy(&objdump_out.stderr)
        );
    }

    // 2. Cross-link aarch64-unknown-linux-gnu
    let elf_arm64 = temp_file("i5_arm64_gnu.elf");
    let res_arm64 = run_mimoid(
        &[
            "compile",
            workloads_json.to_str().unwrap(),
            "-o",
            elf_arm64.to_str().unwrap(),
            "--target",
            "aarch64-unknown-linux-gnu",
            "--linker",
            "mold",
            "--mimoid-link",
            link_bin.to_str().unwrap(),
            "--link-arg",
            "-e",
            "--link-arg",
            "run_sum_loop",
        ],
        &[],
    );
    assert!(
        res_arm64.status.success(),
        "aarch64-unknown-linux-gnu mold link failed: {}",
        String::from_utf8_lossy(&res_arm64.stderr)
    );
    let arm64_bytes = fs::read(&elf_arm64).expect("read arm64 elf");
    assert!(arm64_bytes.starts_with(b"\x7fELF\x02\x01\x01"));
    assert_eq!(u16::from_le_bytes([arm64_bytes[16], arm64_bytes[17]]), 2); // ET_EXEC
    assert_eq!(u16::from_le_bytes([arm64_bytes[18], arm64_bytes[19]]), 183); // EM_AARCH64

    // 2b. Verify PATH resolution when --mimoid-link and MIMOID_LINK_BIN are omitted
    let path_dir = temp_file("i5_path_bin_dir");
    fs::create_dir_all(&path_dir).expect("create temp PATH dir");
    let link_in_path = path_dir.join(if cfg!(windows) {
        "mimoid-link.exe"
    } else {
        "mimoid-link"
    });
    #[cfg(unix)]
    std::os::unix::fs::symlink(&link_bin, &link_in_path)
        .expect("symlink mimoid-link into PATH dir");
    #[cfg(not(unix))]
    fs::copy(&link_bin, &link_in_path).expect("copy mimoid-link into PATH dir");
    let elf_via_path = temp_file("i5_via_path.elf");
    let res_via_path = run_mimoid(
        &[
            "compile",
            workloads_json.to_str().unwrap(),
            "-o",
            elf_via_path.to_str().unwrap(),
            "--target",
            "x86_64-unknown-linux-musl",
            "--linker",
            "mold",
            "--link-arg",
            "-e",
            "--link-arg",
            "run_sum_loop",
        ],
        &[
            ("MIMOID_LINK_BIN", None),
            ("PATH", Some(path_dir.to_str().unwrap())),
        ],
    );
    assert!(
        res_via_path.status.success(),
        "PATH-resolved mimoid-link failed: {}",
        String::from_utf8_lossy(&res_via_path.stderr)
    );
    assert!(
        fs::read(&elf_via_path)
            .unwrap()
            .starts_with(b"\x7fELF\x02\x01\x01")
    );
    let _ = fs::remove_file(&elf_via_path);
    let _ = fs::remove_file(&link_in_path);
    let _ = fs::remove_dir(&path_dir);

    // 3. Rejection boundaries (exit code 2, no silent fallback)
    let json_path = temp_file("i5_main.json");
    fs::write(&json_path, simple_main_json(7)).expect("write json");
    let dummy_out = temp_file("i5_dummy.out");

    for wasm_target in ["wasm32-unknown-unknown", "wasm32-wasip1", "wasm32-wasip2"] {
        let res = run_mimoid(
            &[
                "compile",
                json_path.to_str().unwrap(),
                "-o",
                dummy_out.to_str().unwrap(),
                "--target",
                wasm_target,
                "--linker",
                "mold",
                "--mimoid-link",
                link_bin.to_str().unwrap(),
            ],
            &[],
        );
        assert_eq!(
            res.status.code(),
            Some(2),
            "wasm target {wasm_target} with --linker mold must exit 2"
        );
    }

    let res_emit_obj = run_mimoid(
        &[
            "compile",
            json_path.to_str().unwrap(),
            "-o",
            dummy_out.to_str().unwrap(),
            "--target",
            "x86_64-unknown-linux-musl",
            "--emit",
            "obj",
            "--linker",
            "mold",
            "--mimoid-link",
            link_bin.to_str().unwrap(),
        ],
        &[],
    );
    assert_eq!(
        res_emit_obj.status.code(),
        Some(2),
        "--emit obj with --linker mold must exit 2"
    );

    let res_internal_input = run_mimoid(
        &[
            "compile",
            json_path.to_str().unwrap(),
            "-o",
            dummy_out.to_str().unwrap(),
            "--target",
            "x86_64-unknown-linux-musl",
            "--linker",
            "internal",
            "--link-input",
            "extra.o",
        ],
        &[],
    );
    // ADR 0096: `--linker internal` now accepts `--link-input` and fails with exit code 1 when the input file is missing.
    assert_eq!(
        res_internal_input.status.code(),
        Some(1),
        "--linker internal with missing --link-input must exit 1"
    );

    let res_internal_arg = run_mimoid(
        &[
            "compile",
            json_path.to_str().unwrap(),
            "-o",
            dummy_out.to_str().unwrap(),
            "--target",
            "x86_64-unknown-linux-musl",
            "--linker",
            "internal",
            "--link-arg",
            "-s",
        ],
        &[],
    );
    assert_eq!(
        res_internal_arg.status.code(),
        Some(2),
        "--linker internal with --link-arg must exit 2"
    );

    let res_missing_explicit = run_mimoid(
        &[
            "compile",
            json_path.to_str().unwrap(),
            "-o",
            dummy_out.to_str().unwrap(),
            "--target",
            "x86_64-unknown-linux-musl",
            "--linker",
            "mold",
            "--mimoid-link",
            "/nonexistent/path/to/mimoid-link",
        ],
        &[],
    );
    assert!(
        !res_missing_explicit.status.success(),
        "missing explicit --mimoid-link must fail without fallback"
    );
    assert!(!dummy_out.exists(), "failed link must not write output");

    let res_missing_path = run_mimoid(
        &[
            "compile",
            json_path.to_str().unwrap(),
            "-o",
            dummy_out.to_str().unwrap(),
            "--target",
            "x86_64-unknown-linux-musl",
            "--linker",
            "mold",
        ],
        &[("MIMOID_LINK_BIN", None), ("PATH", Some(""))],
    );
    assert!(
        !res_missing_path.status.success(),
        "missing mimoid-link on PATH/env must fail without fallback"
    );
    assert!(!dummy_out.exists(), "failed link must not write output");

    let _ = fs::remove_file(&elf_x64);
    let _ = fs::remove_file(&elf_arm64);
    let _ = fs::remove_file(&json_path);
    let _ = fs::remove_file(&dummy_out);
}
