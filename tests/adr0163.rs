//! ADR 0163: unknown builtins fail the build with `CompileErrorKind::Lowering`, and the Emet
//! PoC frontend lowers its value-`0` builtins to `IntLit(0)` itself.

use mimoid::ast::parse_module_json;
use mimoid::builtins::{BuiltinKind, ValType};
use mimoid::emet::lower_module_to_frontend_core;
use mimoid::frontend_ir::{
    FrontendBuiltin, FrontendCoreModule, FrontendExpr, FrontendFunc, InlineHint,
    MCORE_IR_SCHEMA_VERSION,
};
use mimoid::{CompileErrorKind, CompileOptions, TargetTriple, compile_ast_json};
use mimoid::{compile_frontend_core, compile_modules};
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

fn int(n: i64) -> FrontendExpr {
    FrontendExpr::IntLit(n)
}

fn func(name: &str, is_pub: bool, params: &[&str], body: FrontendExpr) -> FrontendFunc {
    FrontendFunc {
        name: name.to_owned(),
        is_pub,
        params: params.iter().map(|p| (*p).to_owned()).collect(),
        param_types: vec![ValType::Unknown; params.len()],
        ret_type: ValType::Unknown,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        body,
    }
}

fn module(builtin: (&str, usize), funcs: Vec<FrontendFunc>) -> FrontendCoreModule {
    FrontendCoreModule {
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("emet".to_owned()),
        ctors: Vec::new(),
        builtins: vec![FrontendBuiltin {
            name: builtin.0.to_owned(),
            arity: builtin.1,
            kind: BuiltinKind::Stub,
        }],
        host_effects: Vec::new(),
        funcs,
        origins: Vec::new(),
        cafs: Vec::new(),
    }
}

fn call(name: &str, args: Vec<FrontendExpr>) -> FrontendExpr {
    FrontendExpr::BuiltinCall {
        name: name.to_owned(),
        args,
    }
}

fn opts(target: TargetTriple, optimize: bool) -> CompileOptions {
    CompileOptions {
        target,
        optimize,
        ..CompileOptions::default()
    }
}

fn assert_lowering_error(m: &FrontendCoreModule, o: &CompileOptions, name: &str, arity: usize) {
    let err = compile_frontend_core(m, o).expect_err("unknown builtin must fail the build");
    assert_eq!(err.kind, CompileErrorKind::Lowering, "{err:?}");
    let expected = format!("unknown builtin '{name}' with {arity} argument(s)");
    assert!(err.message.contains(&expected), "{:?}: {err:?}", o.target);
}

#[test]
fn adr0163_i1_unknown_builtin_rejected_at_lowering() {
    for target in [TargetTriple::Wasm32Wasip1, TargetTriple::Aarch64AppleDarwin] {
        // `List.length` declared and called with two arguments.
        let m = module(
            ("List.length", 2),
            vec![func(
                "main",
                true,
                &[],
                call("List.length", vec![int(1), int(2)]),
            )],
        );
        assert_lowering_error(&m, &opts(target, true), "List.length", 2);

        // `Foldable.foldl'` declared with three arguments.
        let m = module(
            ("Foldable.foldl'", 3),
            vec![func(
                "main",
                true,
                &[],
                call("Foldable.foldl'", vec![int(1), int(2), int(3)]),
            )],
        );
        assert_lowering_error(&m, &opts(target, true), "Foldable.foldl'", 3);

        // Only an unreachable function calls the unknown builtin.
        let m = module(
            ("Foldable.foldl'", 3),
            vec![
                func(
                    "dead",
                    false,
                    &["x"],
                    call(
                        "Foldable.foldl'",
                        vec![FrontendExpr::Var("x".to_owned()), int(2), int(3)],
                    ),
                ),
                func("main", true, &[], int(42)),
            ],
        );
        compile_frontend_core(&m, &opts(target, true))
            .unwrap_or_else(|e| panic!("{target:?}: pruned call must compile: {e:?}"));
        assert_lowering_error(&m, &opts(target, false), "Foldable.foldl'", 3);
    }
}

const TAKE_JSON: &str = r#"{
  "decls": [
    {"kind": "sig", "pub": true, "name": "main", "constraints": [],
     "ty": {"kind": "con", "name": "Int", "args": []}},
    {"kind": "eq", "name": "main", "pats": [],
     "rhs": {"kind": "plain", "expr": {
       "kind": "app",
       "fn": {"kind": "var", "mod": "List", "name": "take"},
       "args": [
         {"kind": "num", "val": "2"},
         {"kind": "list", "elems": [
           {"kind": "num", "val": "1"}, {"kind": "num", "val": "2"}, {"kind": "num", "val": "4"}
         ]}
       ]}},
     "wheres": []}
  ]
}"#;

fn contains_builtin_call(e: &FrontendExpr) -> bool {
    format!("{e:?}").contains("BuiltinCall")
}

fn find_tool(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|c| c.is_file())
}

fn run_with_timeout(mut cmd: Command) -> Output {
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn");
    let start = Instant::now();
    loop {
        if child.try_wait().expect("poll child").is_some() {
            return child.wait_with_output().expect("collect output");
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "did not finish within 10 seconds"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn adr0163_i7_poc_emet_zero_builtins_are_explicit() {
    let ast = parse_module_json(TAKE_JSON).expect("parse AST");
    let fc = lower_module_to_frontend_core(&ast).expect("lower PoC Emet");
    let main = fc.funcs.iter().find(|f| f.name == "main").expect("main");
    assert!(!contains_builtin_call(&main.body), "{:?}", main.body);
    assert_eq!(main.body, FrontendExpr::IntLit(0));

    // The program compiles on every listed target and its value is 0.
    for target in [TargetTriple::Wasm32Wasip1, TargetTriple::Aarch64AppleDarwin] {
        compile_modules(std::slice::from_ref(&ast), &opts(target, true))
            .unwrap_or_else(|e| panic!("{target:?}: {e:?}"));
    }
    let out = compile_ast_json(TAKE_JSON, &opts(TargetTriple::Wasm32Wasip1, true))
        .expect("wasip1 build");
    if let Some(wt) = find_tool("wasmtime") {
        let dir = std::env::temp_dir().join(format!("mimoid_adr0163_i7_{}", std::process::id()));
        fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("take.wasm");
        fs::write(&path, &out.artifact).expect("write wasm");
        let mut cmd = Command::new(wt);
        cmd.arg("run").arg(&path);
        let run = run_with_timeout(cmd);
        let _ = fs::remove_dir_all(&dir);
        assert!(run.status.success(), "{run:?}");
        assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "0");
    }
}
