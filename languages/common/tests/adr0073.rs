//! ADR 0073 (`I1`): streaming two-pass `compile_program` drops Pass 1 CSTs immediately
//! and matches eager one-pass output and first-error ordering across multi-file inputs.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_lang_common::cli::{ModuleFrontend, SourceText, compile_program};
use mimoid_lang_common::ir::{CtorRegistry, int, make_module, simple_fn};
use mimoid_lang_common::names::{
    ExportedName, ModuleEntry, ModuleInterface, ModulePath, NameEnv, NameKind,
};
use mimoid_lang_common::peghs::{CstNode, Pos, Span};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

static PARSE_COUNT: AtomicUsize = AtomicUsize::new(0);

fn mock_parse(src: &SourceText) -> Result<CstNode, String> {
    PARSE_COUNT.fetch_add(1, Ordering::SeqCst);
    if let Some(rest) = src.text.strip_prefix("SYNTAX_ERR:") {
        return Err(format!("1:1: syntax error: {}", rest.trim()));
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

fn mock_collect(_src: &SourceText, cst: &CstNode, idx: usize) -> Result<ModuleInterface, String> {
    if let Some(rest) = cst.text.strip_prefix("IFACE_ERR:") {
        return Err(format!("2:1: interface error: {}", rest.trim()));
    }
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
    if let Some(rest) = cst.text.strip_prefix("LOWER_ERR:") {
        return Err(format!("3:1: lower error: {}", rest.trim()));
    }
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

fn compile_eager_reference(inputs: &[(&str, &str)]) -> Result<Vec<FrontendCoreModule>, String> {
    let sources: Vec<SourceText> = inputs
        .iter()
        .map(|(p, t)| SourceText::utf8(Path::new(p), *t))
        .collect();
    let csts = sources
        .iter()
        .map(|s| mock_parse(s).map_err(|e| format!("{}: {e}", s.path.display())))
        .collect::<Result<Vec<_>, String>>()?;
    let ifaces = sources
        .iter()
        .zip(&csts)
        .enumerate()
        .map(|(i, (s, c))| mock_collect(s, c, i).map_err(|e| format!("{}: {e}", s.path.display())))
        .collect::<Result<Vec<_>, String>>()?;
    let env = NameEnv::from_interfaces(&ifaces);
    sources
        .iter()
        .zip(&csts)
        .enumerate()
        .map(|(i, (s, c))| {
            mock_compile(s, c, i, i == 0, &env).map_err(|e| format!("{}: {e}", s.path.display()))
        })
        .collect()
}

#[test]
fn adr0073_i1_streaming_two_pass_matches_eager_and_drops_pass1_csts() {
    let ok_inputs = [
        (Path::new("A.scala"), "alpha"),
        (Path::new("B.scala"), "beta"),
        (Path::new("C.scala"), "gamma"),
    ];
    let eager_refs = &[
        ("A.scala", "alpha"),
        ("B.scala", "beta"),
        ("C.scala", "gamma"),
    ];
    let expected = compile_eager_reference(eager_refs).expect("eager compile");

    PARSE_COUNT.store(0, Ordering::SeqCst);
    let streaming = compile_program(&MOCK_FRONTEND, &ok_inputs).expect("streaming compile");
    let parses_done = PARSE_COUNT.load(Ordering::SeqCst);
    assert_eq!(streaming, expected, "streaming modules must equal eager");
    assert_eq!(
        parses_done, 6,
        "multi-file streaming must drop Pass 1 CSTs and re-parse in Pass 2 (got {parses_done})"
    );

    // Error ordering across files must match the lowest input index first.
    let err_inputs = [
        (Path::new("Ok.scala"), "ok"),
        (Path::new("Second.scala"), "LOWER_ERR: bad2"),
        (Path::new("Third.scala"), "LOWER_ERR: bad3"),
    ];
    let err = compile_program(&MOCK_FRONTEND, &err_inputs).expect_err("must error");
    assert!(err.starts_with("Second.scala:3:1:"), "got: {err}");

    let parse_err_inputs = [
        (Path::new("Ok.scala"), "ok"),
        (Path::new("P2.scala"), "SYNTAX_ERR: p2"),
        (Path::new("P3.scala"), "SYNTAX_ERR: p3"),
    ];
    let perr = compile_program(&MOCK_FRONTEND, &parse_err_inputs).expect_err("must error");
    assert!(perr.starts_with("P2.scala:1:1:"), "got: {perr}");
}
