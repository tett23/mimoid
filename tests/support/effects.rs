//! Programs with effects that the tests build, run, and compare with an expected output.
#![allow(dead_code, unused_imports)]

#[path = "busy_exe.rs"]
mod busy_exe;
#[path = "../../crates/mimoid-ir/tests/support/adr0170_cases.rs"]
pub mod cases;

pub use cases::{app, if_, int, lazy, let_, module, prim, var};
use mimoid::builtins::ValType;
use mimoid::frontend_ir::{
    FrontendAlt, FrontendCoreModule, FrontendCtor, FrontendExpr as E, FrontendFunc,
    FrontendHandler, FrontendRecBinding, HandlerKind, InlineHint,
};
use mimoid::mcore::{CycleMode, TAG_EFF_RAW_CTX};
use mimoid::{CompileOptions, EmitKind, PrimOp, TargetTriple, compile_frontend_core};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

pub const CYCLE: &str = "mimoid: runtime error 3: cyclic thunk";

pub fn add(a: E, b: E) -> E {
    prim(PrimOp::Add, vec![a, b])
}

pub fn gt(a: E, b: i64) -> E {
    prim(PrimOp::Gt, vec![a, int(b)])
}

pub fn force(name: &str) -> E {
    E::Force(Box::new(var(name)))
}

pub fn perform(op: &str, arg: E) -> E {
    E::Perform {
        eff: op.split('.').next().map(str::to_owned),
        op: op.to_owned(),
        effect_key: None,
        args: vec![arg],
    }
}

pub fn get() -> E {
    perform("Src.get", int(1))
}

pub fn resume(value: E) -> E {
    E::Resume(Box::new(value))
}

pub fn throw(value: E) -> E {
    E::Throw(Box::new(value))
}

pub fn catch(body: E, handler: E) -> E {
    E::TryCatch {
        body: Box::new(body),
        catch_var: "e".to_owned(),
        handler: Box::new(handler),
    }
}

pub fn closure(func: &str, captures: Vec<E>) -> E {
    E::Closure {
        func: func.to_owned(),
        captures,
    }
}

pub fn call(f: E, args: Vec<E>) -> E {
    E::CallClosure {
        closure: Box::new(f),
        args,
        is_tail: false,
    }
}

pub fn clause(op: &str, kind: HandlerKind, params: &[&str], body: E) -> FrontendHandler {
    FrontendHandler {
        op: op.to_owned(),
        effect_match: None,
        params: params.iter().map(|p| (*p).to_owned()).collect(),
        kind,
        body,
    }
}

pub fn abort(op: &str, body: E) -> FrontendHandler {
    clause(op, HandlerKind::Abortive, &["a"], body)
}

pub fn tail(op: &str, body: E) -> FrontendHandler {
    clause(op, HandlerKind::TailResumptive, &["a"], resume(body))
}

pub fn general(op: &str, body: E) -> FrontendHandler {
    clause(op, HandlerKind::GeneralCont, &["a"], body)
}

pub fn handle(body: E, handlers: Vec<FrontendHandler>) -> E {
    E::Handle {
        body: Box::new(body),
        handlers,
        ret: None,
    }
}

pub fn member(name: &str, value: E) -> FrontendRecBinding {
    FrontendRecBinding {
        name: name.to_owned(),
        cycle_mode: CycleMode::Blackhole,
        value: Box::new(value),
    }
}

pub fn list(items: Vec<E>) -> E {
    items.into_iter().rev().fold(
        E::MakeCon {
            tag: 0,
            ctor_name: "Nil".to_owned(),
            fields: vec![],
        },
        |rest, item| E::MakeCon {
            tag: 1,
            ctor_name: "Cons".to_owned(),
            fields: vec![item, rest],
        },
    )
}

/// `case list of { Cons h t -> body }`
pub fn uncons(scrutinee: E, h: &str, t: &str, body: E) -> E {
    E::Case {
        scrutinee: Box::new(scrutinee),
        alts: vec![FrontendAlt {
            tag: 1,
            ctor_name: "Cons".to_owned(),
            bindings: vec![h.to_owned(), t.to_owned()],
            body,
        }],
        default: Some(Box::new(int(0))),
    }
}

pub fn func(name: &str, params: &[&str], body: E) -> FrontendFunc {
    let params: Vec<_> = params.iter().map(|p| (*p, ValType::Unknown)).collect();
    FrontendFunc {
        inline_hint: InlineHint::None,
        ..cases::func(name, &params, ValType::Unknown, body)
    }
}

/// A program and what it writes.
pub struct Case {
    pub name: &'static str,
    pub funcs: Vec<FrontendFunc>,
    pub main: E,
    pub expected: String,
}

pub fn case(
    name: &'static str,
    funcs: Vec<FrontendFunc>,
    main: E,
    expected: impl ToString,
) -> Case {
    Case {
        name,
        funcs,
        main,
        expected: expected.to_string(),
    }
}

/// `g x = body where { n = perform Src.get 1 }`, and `main` with `g arg`.
pub fn with_n(
    name: &'static str,
    body: E,
    main: impl FnOnce(E) -> E,
    arg: i64,
    expected: impl ToString,
) -> Case {
    let g = func("g", &["x"], lazy("n", get(), body));
    case(name, vec![g], main(app("g", vec![int(arg)])), expected)
}

pub fn ir(c: &Case) -> FrontendCoreModule {
    let main = cases::func("main", &[], ValType::Scalar, c.main.clone());
    let mut m = module(c.funcs.iter().cloned().chain([main]).collect());
    let fields = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect();
    m.ctors.extend([
        FrontendCtor {
            name: "Nil".to_owned(),
            tag: 0,
            arity: 0,
            field_names: vec![],
            field_types: vec![],
        },
        FrontendCtor {
            name: "Cons".to_owned(),
            tag: 1,
            arity: 2,
            field_names: fields(&["h", "t"]),
            field_types: vec![ValType::Unknown, ValType::Unknown],
        },
        FrontendCtor {
            name: "__EffRawCtx".to_owned(),
            tag: TAG_EFF_RAW_CTX,
            arity: 2,
            field_names: fields(&["deep", "shallow"]),
            field_types: vec![ValType::HeapPtr, ValType::HeapPtr],
        },
    ]);
    m
}

pub fn temp_file(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!("mimoid_effects_{}", std::process::id()));
    fs::create_dir_all(&dir).expect("temp dir");
    dir.join(format!("{}_{name}", NEXT.fetch_add(1, Ordering::Relaxed)))
}

pub fn host_target() -> Option<TargetTriple> {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some(TargetTriple::Aarch64AppleDarwin)
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some(TargetTriple::Aarch64UnknownLinuxGnu)
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some(TargetTriple::X86_64UnknownLinuxGnu)
    } else {
        None
    }
}

pub fn targets() -> Vec<TargetTriple> {
    let wasmtime = Command::new("wasmtime").arg("--version").output().is_ok();
    host_target()
        .into_iter()
        .chain(wasmtime.then_some(TargetTriple::Wasm32Wasip1))
        .collect()
}

/// The output of `c`, or its first error line.
pub fn run(c: &Case, target: TargetTriple, optimize: bool) -> String {
    let opts = CompileOptions {
        target,
        emit: EmitKind::Exe,
        optimize,
        ..CompileOptions::default()
    };
    let exe = match compile_frontend_core(&ir(c), &opts) {
        Ok(out) => out.artifact,
        Err(e) => return format!("compile: {e:?}"),
    };
    let path = temp_file(c.name);
    fs::write(&path, exe).expect("write the program");
    let mut command = if target == TargetTriple::Wasm32Wasip1 {
        let mut wasmtime = Command::new("wasmtime");
        wasmtime.arg("run").arg(&path);
        wasmtime
    } else {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
        }
        Command::new(&path)
    };
    let out = busy_exe::output(&mut command);
    let _ = fs::remove_file(&path);
    let text = if out.status.success() {
        out.stdout
    } else {
        out.stderr
    };
    let text = String::from_utf8_lossy(&text);
    text.lines().next().unwrap_or_default().to_owned()
}

pub fn check(cases: &[Case]) {
    let wrong: Vec<String> = targets()
        .into_iter()
        .flat_map(|target| [true, false].map(|optimize| (target, optimize)))
        .flat_map(|(target, optimize)| {
            cases.iter().filter_map(move |c| {
                let out = run(c, target, optimize);
                (out != c.expected).then(|| {
                    format!(
                        "{} {target:?} optimize={optimize}: {out}, expected {}",
                        c.name, c.expected
                    )
                })
            })
        })
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// `map f l`
pub fn map_func() -> FrontendFunc {
    func(
        "map",
        &["f", "l"],
        E::Case {
            scrutinee: Box::new(var("l")),
            alts: vec![FrontendAlt {
                tag: 1,
                ctor_name: "Cons".to_owned(),
                bindings: vec!["h".to_owned(), "t".to_owned()],
                body: E::MakeCon {
                    tag: 1,
                    ctor_name: "Cons".to_owned(),
                    fields: vec![
                        call(var("f"), vec![var("h")]),
                        app("map", vec![var("f"), var("t")]),
                    ],
                },
            }],
            default: Some(Box::new(list(vec![]))),
        },
    )
}

/// `sum l`
pub fn sum_func() -> FrontendFunc {
    func(
        "sum",
        &["l"],
        uncons(
            var("l"),
            "h",
            "t",
            add(var("h"), app("sum", vec![var("t")])),
        ),
    )
}

/// Checks that a program that calls `c` again and again keeps no memory.
pub fn check_reclaims(c: &Case) {
    for optimize in [true, false] {
        let mut m = ir(c);
        for f in m.funcs.iter_mut().filter(|f| f.name == "main") {
            f.name = "lib_entry".to_owned();
        }
        let opts = CompileOptions {
            target: TargetTriple::Wasm32UnknownUnknown,
            emit: EmitKind::StaticLib,
            optimize,
            ..CompileOptions::for_embedding()
        };
        let out = compile_frontend_core(&m, &opts).expect("compile");
        let path = temp_file("heap.wasm");
        fs::write(&path, &out.wasm).expect("write");
        let js = "const e = new WebAssembly.Instance(new WebAssembly.Module(\
                  require('fs').readFileSync(process.argv[1]))).exports;\
                  const r = e.lib_entry(); const a = e.__mimoid_heap_in_use();\
                  for (let i = 0; i < 20; i++) e.lib_entry();\
                  e.__mimoid_collect_cycles?.();\
                  console.log(`${r} ${e.__mimoid_heap_in_use() <= a}`)";
        let run = busy_exe::output(Command::new("node").arg("-e").arg(js).arg(&path));
        let _ = fs::remove_file(&path);
        assert_eq!(
            String::from_utf8_lossy(&run.stdout).trim(),
            format!("{} true", c.expected),
            "{} optimize={optimize} {}",
            c.name,
            String::from_utf8_lossy(&run.stderr)
        );
    }
}
