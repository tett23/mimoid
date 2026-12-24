//! ADR 0088: parallel parsing controlled by `MIMOID_PARSE_THREADS`, stride assignment,
//! `COMPILE_STACK_BYTES` worker stacks, and deterministic lowest-index error reporting.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_lang_common::cli::{
    ModuleFrontend, PARSE_THREADS_ENV, SourceText, compile_program, compile_sources_with_threads,
    parse_thread_count,
};
use mimoid_lang_common::ir::{CtorRegistry, int, make_module, simple_fn};
use mimoid_lang_common::names::{
    ExportedName, ModuleEntry, ModuleInterface, ModulePath, NameEnv, NameKind,
};
use mimoid_lang_common::peghs::{CstNode, Pos, Span};
use std::path::Path;
use std::sync::Mutex;

static ENV_LOCK: Mutex<()> = Mutex::new(());

fn mock_parse(src: &SourceText) -> Result<CstNode, String> {
    if let Some(rest) = src.text.strip_prefix("SYNTAX_ERR:") {
        // Delay lower-indexed files slightly when testing parallel error ordering
        // so higher-indexed threads finish first if they don't respect input order.
        if src.path.to_string_lossy().contains("second") {
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        return Err(format!("1:1: syntax error: {}", rest.trim()));
    }
    if let Some(depth_str) = src.text.strip_prefix("DEEP:") {
        let depth: usize = depth_str.trim().parse().expect("valid depth");
        let reached = recurse_deep(depth);
        let pos = Pos {
            offset: 0,
            line: 1,
            column: 1,
        };
        return Ok(CstNode {
            is_token: true,
            kind: "MockUnit".to_owned(),
            label: None,
            text: format!("deep_{reached}"),
            span: Span {
                start: pos,
                end: pos,
            },
            children: Vec::new(),
        });
    }
    let pos = Pos {
        offset: 0,
        line: 1,
        column: 1,
    };
    Ok(CstNode {
        is_token: true,
        kind: "MockUnit".to_owned(),
        label: None,
        text: src.text.clone(),
        span: Span {
            start: pos,
            end: pos,
        },
        children: Vec::new(),
    })
}

#[inline(never)]
fn recurse_deep(n: usize) -> usize {
    let mut buf = [0u64; 16];
    buf[0] = n as u64;
    std::hint::black_box(&buf);
    if n == 0 { 0 } else { 1 + recurse_deep(n - 1) }
}

fn mock_collect(_src: &SourceText, cst: &CstNode, idx: usize) -> Result<ModuleInterface, String> {
    let name = cst.text.trim().to_owned();
    Ok(ModuleInterface {
        input_index: idx,
        modules: vec![ModuleEntry::new(
            ModulePath::from_dotted("pkg"),
            vec![ExportedName {
                name: name.clone(),
                symbol: format!("pkg__{name}"),
                kind: NameKind::Function { arity: 0 },
                public: true,
            }],
        )],
    })
}

fn mock_compile(
    _src: &SourceText,
    cst: &CstNode,
    idx: usize,
    _is_entry: bool,
    env: &NameEnv,
) -> Result<FrontendCoreModule, String> {
    let name = cst.text.trim();
    let exported = env
        .lookup_public(&ModulePath::from_dotted("pkg"), name)
        .ok_or_else(|| format!("1:1: missing `{name}`"))?;
    let f = simple_fn(exported.symbol.clone(), true, Vec::new(), int(idx as i64));
    Ok(make_module("mock", CtorRegistry::new(), vec![f]))
}

fn mock_dump(s: &str) -> Result<String, String> {
    Ok(s.to_owned())
}

const MOCK_FRONTEND: ModuleFrontend = ModuleFrontend {
    parse: mock_parse,
    collect_interface: mock_collect,
    compile_source: mock_compile,
    dump_cst: mock_dump,
    compile_library: None,
    infer: None,
};

#[test]
fn adr0088_i2_parse_thread_count_boundary_values() {
    assert_eq!(parse_thread_count(None, 4), 1);
    assert_eq!(parse_thread_count(Some(""), 4), 1);
    assert_eq!(parse_thread_count(Some("0"), 4), 1);
    assert_eq!(parse_thread_count(Some("-2"), 4), 1);
    assert_eq!(parse_thread_count(Some("abc"), 4), 1);
    assert_eq!(parse_thread_count(Some("1"), 4), 1);
    assert_eq!(parse_thread_count(Some("4"), 4), 4);
    assert_eq!(parse_thread_count(Some("16"), 3), 3);
    assert_eq!(parse_thread_count(Some("4"), 0), 1);
}

#[test]
fn adr0088_i2_parallel_matches_sequential_and_handles_env_var() {
    let inputs = [
        (Path::new("a.fs"), "alpha"),
        (Path::new("b.fs"), "beta"),
        (Path::new("c.fs"), "gamma"),
        (Path::new("d.fs"), "delta"),
        (Path::new("e.fs"), "epsilon"),
    ];

    let seq = compile_sources_with_threads(&MOCK_FRONTEND, &inputs, 1).expect("seq compile");
    let par = compile_sources_with_threads(&MOCK_FRONTEND, &inputs, 4).expect("par compile");
    let over = compile_sources_with_threads(&MOCK_FRONTEND, &inputs, 32).expect("over compile");
    assert_eq!(par, seq);
    assert_eq!(over, seq);

    let _guard = ENV_LOCK.lock().expect("lock env");
    let prev = std::env::var_os(PARSE_THREADS_ENV);
    for val in [
        None,
        Some("0"),
        Some("-1"),
        Some("abc"),
        Some("1"),
        Some("4"),
    ] {
        match val {
            Some(v) => unsafe { std::env::set_var(PARSE_THREADS_ENV, v) },
            None => unsafe { std::env::remove_var(PARSE_THREADS_ENV) },
        }
        let got = compile_program(&MOCK_FRONTEND, &inputs).expect("compile_program");
        assert_eq!(got, seq, "mismatch for {PARSE_THREADS_ENV}={val:?}");
    }
    match prev {
        Some(v) => unsafe { std::env::set_var(PARSE_THREADS_ENV, v) },
        None => unsafe { std::env::remove_var(PARSE_THREADS_ENV) },
    }
}

#[test]
fn adr0088_i3_parallel_error_returns_lowest_input_index() {
    let inputs = [
        (Path::new("first.fs"), "ok1"),
        (Path::new("second.fs"), "SYNTAX_ERR: err2"),
        (Path::new("third.fs"), "ok3"),
        (Path::new("fourth.fs"), "SYNTAX_ERR: err4"),
    ];
    let err_seq = compile_sources_with_threads(&MOCK_FRONTEND, &inputs, 1).expect_err("seq err");
    let err_par = compile_sources_with_threads(&MOCK_FRONTEND, &inputs, 4).expect_err("par err");
    assert!(
        err_seq.starts_with("second.fs:1:1:"),
        "expected second.fs error, got: {err_seq}"
    );
    assert_eq!(err_par, err_seq);
}

#[test]
fn adr0088_i4_parallel_workers_have_compile_stack_bytes() {
    // 450_000 frames * ~192 bytes/frame ~= 86 MiB: overflows 64 MiB, fits in 512 MiB.
    let inputs = [
        (Path::new("deep1.fs"), "DEEP:450000"),
        (Path::new("deep2.fs"), "DEEP:450000"),
    ];
    let mods = compile_sources_with_threads(&MOCK_FRONTEND, &inputs, 2).expect("deep parallel");
    assert_eq!(mods.len(), 2);
}
