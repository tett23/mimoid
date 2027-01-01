use mimoid::frontend_ir::{
    FrontendCoreModule, FrontendCtor, FrontendExpr, FrontendFunc, FrontendValType, IntKind,
    MCORE_IR_SCHEMA_VERSION, PrimOp, parse_frontend_core_binary,
};
use mimoid::{
    CompileErrorKind, CompileOptions, EmitKind, TargetTriple, compile_frontend_core,
    compile_mcore_binary, link_frontend_modules,
};
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn emit_for_target(target: TargetTriple) -> EmitKind {
    match target {
        TargetTriple::Wasm32UnknownUnknown
        | TargetTriple::Wasm32Wasip1
        | TargetTriple::Wasm32Wasip2 => EmitKind::Auto,
        _ => EmitKind::Obj,
    }
}

fn simple_func(name: &str, is_pub: bool, body: FrontendExpr) -> FrontendFunc {
    FrontendFunc {
        name: name.to_owned(),
        is_pub,
        params: vec!["x".to_owned()],
        param_types: vec![FrontendValType::Scalar],
        ret_type: FrontendValType::Scalar,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: Default::default(),
        body,
    }
}

#[test]
fn adr0026_i1_cargo_boundary_and_empty_deps() {
    let cargo_toml = fs::read_to_string(repo_root().join("Cargo.toml")).expect("read Cargo.toml");
    let mut section = String::new();
    let mut deps_entries = Vec::new();
    let mut dev_deps_entries = Vec::new();
    for raw_line in cargo_toml.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line.to_owned();
            continue;
        }
        if section == "[dependencies]" && !line.contains("path = \"crates/") {
            deps_entries.push(line.to_owned());
        } else if section == "[dev-dependencies]" {
            dev_deps_entries.push(line.to_owned());
        }
    }
    assert!(
        deps_entries.is_empty(),
        "root Cargo.toml [dependencies] must remain empty, found: {deps_entries:?}"
    );
    assert!(
        dev_deps_entries.is_empty(),
        "root Cargo.toml [dev-dependencies] must remain empty, found: {dev_deps_entries:?}"
    );
    assert!(
        !cargo_toml.contains("libfuzzer-sys") && !cargo_toml.contains("arbitrary"),
        "root Cargo.toml must not reference fuzz dependencies"
    );
}

#[cfg(feature = "emet-frontend")]
#[test]
fn adr0026_i2_json_depth_boundary_at_limit_and_overflow() {
    use mimoid::compile_ast_json;
    use mimoid::json::{JSON_MAX_DEPTH, parse_json};

    assert_eq!(JSON_MAX_DEPTH, 512);
    const LIMIT: usize = JSON_MAX_DEPTH;

    let nested_arr_at_limit = format!("{}0{}", "[".repeat(LIMIT), "]".repeat(LIMIT));
    let nested_empty_arr_at_limit = format!("{}{}", "[".repeat(LIMIT), "]".repeat(LIMIT));
    let nested_obj_at_limit = format!("{}0{}", "{\"a\":".repeat(LIMIT), "}".repeat(LIMIT));
    let nested_empty_obj_at_limit = format!(
        "{}{}{}",
        "{\"a\":".repeat(LIMIT - 1),
        "{}",
        "}".repeat(LIMIT - 1)
    );

    assert!(
        parse_json(&nested_arr_at_limit).is_ok(),
        "depth {LIMIT} non-empty array should be accepted"
    );
    assert!(
        parse_json(&nested_empty_arr_at_limit).is_ok(),
        "depth {LIMIT} empty array should be accepted"
    );
    assert!(
        parse_json(&nested_obj_at_limit).is_ok(),
        "depth {LIMIT} non-empty object should be accepted"
    );
    assert!(
        parse_json(&nested_empty_obj_at_limit).is_ok(),
        "depth {LIMIT} empty object should be accepted"
    );

    let over_limit = LIMIT + 1;
    let nested_arr_over = format!("{}0{}", "[".repeat(over_limit), "]".repeat(over_limit));
    let nested_empty_arr_over = format!("{}{}", "[".repeat(over_limit), "]".repeat(over_limit));
    let nested_obj_over = format!(
        "{}0{}",
        "{\"a\":".repeat(over_limit),
        "}".repeat(over_limit)
    );
    let nested_empty_obj_over = format!(
        "{}{}{}",
        "{\"a\":".repeat(over_limit - 1),
        "{}",
        "}".repeat(over_limit - 1)
    );

    assert!(
        parse_json(&nested_arr_over).is_err(),
        "depth {over_limit} non-empty array must return Err"
    );
    assert!(
        parse_json(&nested_empty_arr_over).is_err(),
        "depth {over_limit} empty array must return Err"
    );
    assert!(
        parse_json(&nested_obj_over).is_err(),
        "depth {over_limit} non-empty object must return Err"
    );
    assert!(
        parse_json(&nested_empty_obj_over).is_err(),
        "depth {over_limit} empty object must return Err"
    );

    let opts = CompileOptions::for_embedding();
    assert!(
        compile_ast_json(&nested_arr_at_limit, &opts).is_err(),
        "non-AST JSON at depth limit must return Err"
    );
    assert!(
        compile_ast_json(&nested_arr_over, &opts).is_err(),
        "JSON array over depth limit must return Err without panic"
    );
    assert!(
        compile_ast_json(&nested_obj_over, &opts).is_err(),
        "JSON object over depth limit must return Err without panic"
    );
    for malformed in ["", "{", "[", r#"{"\uZZZZ":1}"#, "\"\x01\"", "null trailing"] {
        assert!(
            compile_ast_json(malformed, &opts).is_err(),
            "malformed JSON/AST '{malformed}' must return Err"
        );
    }
}

#[test]
fn adr0026_i3_malformed_mcor_count_and_c_abi_errors_no_panic() {
    let forged_str_count: Vec<u8> = vec![
        b'M', b'C', b'O', b'R', // magic
        1, 0, // schema_version = 1
        0, 0, // flags = 0
        0xff, 0xff, 0xff, 0xff, 0x0f, // huge ULEB str_count
    ];
    let forged_str_len: Vec<u8> = vec![
        b'M', b'C', b'O', b'R', // magic
        1, 0, // schema_version = 1
        0, 0, // flags = 0
        1, // str_count = 1
        0xff, 0xff, 0xff, 0x7f, // str len >> remaining bytes
        b'a',
    ];
    let cases: &[&[u8]] = &[
        b"",
        b"MCOR",
        b"NOPE\x01\x00\x00\x00",
        b"MCOR\x63\x00\x00\x00",
        b"MCOR\x01\x00\xff\xff",
        &forged_str_count,
        &forged_str_len,
    ];
    let opts = CompileOptions::for_embedding();
    for (idx, bytes) in cases.iter().enumerate() {
        assert!(
            parse_frontend_core_binary(bytes).is_err(),
            "malformed MCOR case #{idx} must fail parse_frontend_core_binary"
        );
        let err = compile_mcore_binary(bytes, &opts)
            .expect_err("malformed MCOR must fail compile_mcore_binary");
        assert!(
            matches!(
                err.kind,
                CompileErrorKind::Decode | CompileErrorKind::Validation
            ),
            "unexpected error kind {:?} for case #{idx}",
            err.kind
        );
    }
}

#[cfg(feature = "c-abi")]
#[test]
fn adr0026_i3_c_abi_invalid_options_and_empty_mcore_safe_free() {
    use mimoid::c_abi::{
        MimoidCompileOptions, MimoidCompileResult, mimoid_compile_mcore, mimoid_free_result,
    };
    use std::ffi::CStr;
    use std::ptr;

    fn zero_result() -> MimoidCompileResult {
        MimoidCompileResult {
            status: 0,
            error_kind: 0,
            artifact_ptr: ptr::null_mut(),
            artifact_len: 0,
            abi_ptr: ptr::null_mut(),
            abi_len: 0,
            error_msg: ptr::null_mut(),
        }
    }

    fn base_opts() -> MimoidCompileOptions {
        MimoidCompileOptions {
            target: 0,
            emit: 0,
            optimize: 1,
            metering: 0,
            step_limit: 0,
            depth_limit: 0,
            heap_limit: 0,
            trap_mode: 0,
            host_dispatch: 0,
            host_import_module: ptr::null(),
            symbol_prefix: ptr::null(),
        }
    }

    let mut res = zero_result();
    let rc = unsafe { mimoid_compile_mcore(ptr::null(), 0, ptr::null(), &mut res) };
    assert_eq!(rc, 1);
    assert_eq!(res.status, 1);
    assert!(res.artifact_ptr.is_null());
    assert!(res.abi_ptr.is_null());
    assert!(!res.error_msg.is_null());
    let msg = unsafe { CStr::from_ptr(res.error_msg) }
        .to_str()
        .expect("utf8 error_msg");
    assert!(!msg.is_empty());
    unsafe { mimoid_free_result(&mut res) };
    assert!(res.error_msg.is_null());

    let mut bad_target = base_opts();
    bad_target.target = 99;
    let mut bad_emit = base_opts();
    bad_emit.emit = 99;
    let mut bad_metering = base_opts();
    bad_metering.metering = 99;
    let mut bad_trap = base_opts();
    bad_trap.trap_mode = 99;
    let mut bad_dispatch = base_opts();
    bad_dispatch.host_dispatch = 99;

    for invalid_opts in [bad_target, bad_emit, bad_metering, bad_trap, bad_dispatch] {
        let mut r = zero_result();
        let rc = unsafe { mimoid_compile_mcore(ptr::null(), 0, &invalid_opts, &mut r) };
        assert_eq!(rc, 1);
        assert_eq!(r.status, 1);
        assert_eq!(r.error_kind, 2); // Validation
        assert!(!r.error_msg.is_null());
        unsafe { mimoid_free_result(&mut r) };
        assert!(r.error_msg.is_null());
    }

    let rc_null_out = unsafe { mimoid_compile_mcore(ptr::null(), 0, ptr::null(), ptr::null_mut()) };
    assert_eq!(rc_null_out, -1);
    unsafe { mimoid_free_result(ptr::null_mut()) };
}

#[test]
fn adr0026_i4_structured_multi_module_regression_cases() {
    let base_ctor = FrontendCtor {
        name: "Boxed".to_owned(),
        tag: 1,
        arity: 1,
        field_names: vec!["val".to_owned()],
        field_types: vec![FrontendValType::Scalar],
    };

    let helper_mod = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("fuzz-test-a".to_owned()),
        ctors: vec![base_ctor.clone()],
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![simple_func(
            "inc",
            false,
            FrontendExpr::Prim {
                op: PrimOp::Add,
                kind: IntKind::Unresolved,
                args: vec![FrontendExpr::Var("x".to_owned()), FrontendExpr::IntLit(1)],
            },
        )],
    };

    let entry_mod = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("fuzz-test-b".to_owned()),
        ctors: vec![base_ctor],
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![simple_func(
            "main",
            true,
            FrontendExpr::App {
                func: "inc".to_owned(),
                args: vec![FrontendExpr::Var("x".to_owned())],
                is_tail: true,
            },
        )],
    };

    let linked = link_frontend_modules(&[helper_mod.clone(), entry_mod.clone()])
        .expect("compatible multi-module link should succeed");
    for target in TargetTriple::all() {
        let opts = CompileOptions {
            target,
            emit: emit_for_target(target),
            ..CompileOptions::for_embedding()
        };
        let out = compile_frontend_core(&linked, &opts)
            .unwrap_or_else(|e| panic!("compile linked module for {target:?} failed: {e}"));
        assert!(
            !out.artifact.is_empty(),
            "empty artifact for target {target:?}"
        );
        match target {
            TargetTriple::Wasm32UnknownUnknown | TargetTriple::Wasm32Wasip1 => {
                assert!(
                    out.artifact.starts_with(b"\0asm\x01\0\0\0"),
                    "core wasm header mismatch on {target:?}"
                );
            }
            TargetTriple::Wasm32Wasip2 => {
                assert!(
                    out.artifact.starts_with(b"\0asm\x0d\0\x01\0"),
                    "component wasm header mismatch on {target:?}"
                );
            }
            _ => {}
        }
    }

    let conflicting_func_mod = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: None,
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![simple_func(
            "inc",
            false,
            FrontendExpr::Prim {
                op: PrimOp::Add,
                kind: IntKind::Unresolved,
                args: vec![FrontendExpr::Var("x".to_owned()), FrontendExpr::IntLit(2)],
            },
        )],
    };
    let err_func = link_frontend_modules(&[helper_mod.clone(), conflicting_func_mod])
        .expect_err("conflicting function definition must fail");
    assert_eq!(err_func.kind, CompileErrorKind::Validation);

    let conflicting_ctor_mod = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: None,
        ctors: vec![FrontendCtor {
            name: "Boxed".to_owned(),
            tag: 2,
            arity: 1,
            field_names: vec!["val".to_owned()],
            field_types: vec![FrontendValType::Scalar],
        }],
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: Vec::new(),
    };
    let err_ctor = link_frontend_modules(&[helper_mod, conflicting_ctor_mod])
        .expect_err("conflicting ctor definition must fail");
    assert_eq!(err_ctor.kind, CompileErrorKind::Validation);
}
