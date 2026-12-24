//! ADR 0052: module-qualified symbols and the shared name environment.

use mimoid_lang_common::ir::Fresh;
use mimoid_lang_common::names::{
    ExportedName, ModuleEntry, ModuleInterface, ModulePath, NameEnv, NameKind, generated_symbol,
    qualified_symbol,
};
use mimoid_lang_common::peghs::{CstNode, Pos, Span, unknown_module, unresolved_name};

fn node_at(line: usize, column: usize, text: &str) -> CstNode {
    let pos = Pos {
        offset: 0,
        line,
        column,
    };
    let span = Span {
        start: pos,
        end: pos,
    };
    CstNode {
        is_token: false,
        kind: "ValLongident".to_owned(),
        label: None,
        text: String::new(),
        span,
        children: vec![CstNode {
            is_token: true,
            kind: "LidTok".to_owned(),
            label: None,
            text: text.to_owned(),
            span,
            children: Vec::new(),
        }],
    }
}

fn fname(name: &str, module: &str) -> ExportedName {
    ExportedName {
        name: name.to_owned(),
        symbol: qualified_symbol(&ModulePath::from_dotted(module), name),
        kind: NameKind::Function { arity: 1 },
        public: true,
    }
}

#[test]
fn adr0052_i1_qualified_symbol_joins_module_path_and_name() {
    assert_eq!(
        qualified_symbol(&ModulePath::from_dotted("a.b.C"), "f"),
        "a__b__C__f"
    );
    assert_eq!(
        qualified_symbol(&ModulePath::from_dotted("std/core/list"), "map"),
        "std__core__list__map"
    );
    assert_eq!(qualified_symbol(&ModulePath::default(), "f"), "f");
}

#[test]
fn adr0052_i1_generated_symbol_includes_module_path_and_input_index() {
    let util = ModulePath::from_dotted("Util");
    assert_eq!(generated_symbol(&util, 3, "_lam_7"), "Util__1f3__lam_7");
    assert_ne!(
        generated_symbol(&util, 1, "_lam_0"),
        generated_symbol(&util, 2, "_lam_0")
    );
    assert_ne!(
        generated_symbol(&ModulePath::from_dotted("A"), 1, "_lam_0"),
        generated_symbol(&ModulePath::from_dotted("B"), 1, "_lam_0")
    );
}

#[test]
fn adr0052_i1_fresh_with_prefix_qualifies_generated_names() {
    let mut fresh = Fresh::with_prefix(generated_symbol(&ModulePath::from_dotted("A"), 2, ""));
    assert_eq!(fresh.fresh("_lam"), "A__1f2__lam_0");
    assert_eq!(fresh.fresh("_lam"), "A__1f2__lam_1");
    let mut plain = Fresh::default();
    assert_eq!(plain.fresh("_lam"), "_lam_0");
}

#[test]
fn adr0052_i3_unresolved_name_message_has_line_column_and_name() {
    assert_eq!(
        unresolved_name(&node_at(2, 20, "f")),
        "2:20: unresolved name `f`"
    );
}

#[test]
fn adr0052_i3_unknown_module_message_has_line_column_and_name() {
    assert_eq!(
        unknown_module(&node_at(1, 1, "open"), "Nope"),
        "1:1: unknown module `Nope`"
    );
}

#[test]
fn adr0052_name_env_merges_interfaces_and_looks_up_names() {
    let a = ModuleInterface {
        input_index: 1,
        modules: vec![ModuleEntry::new(
            ModulePath::from_dotted("A"),
            vec![fname("f", "A")],
        )],
    };
    let b = ModuleInterface {
        input_index: 2,
        modules: vec![ModuleEntry::new(
            ModulePath::from_dotted("B"),
            vec![
                fname("f", "B"),
                ExportedName {
                    public: false,
                    ..fname("g", "B")
                },
            ],
        )],
    };
    let env = NameEnv::from_interfaces(&[a, b]);
    let pa = ModulePath::from_dotted("A");
    let pb = ModulePath::from_dotted("B");
    assert!(env.has_module(&pa));
    assert!(!env.has_module(&ModulePath::from_dotted("C")));
    assert_eq!(
        env.lookup(&pa, "f").map(|n| n.symbol.as_str()),
        Some("A__f")
    );
    assert_eq!(
        env.lookup(&pb, "f").map(|n| n.symbol.as_str()),
        Some("B__f")
    );
    assert_eq!(
        env.lookup(&pb, "g").map(|n| n.symbol.as_str()),
        Some("B__g")
    );
    assert!(env.lookup_public(&pb, "g").is_none());
    assert!(env.lookup(&pa, "g").is_none());
}

#[test]
fn adr0052_i4_name_env_does_not_depend_on_interface_order() {
    let a = ModuleInterface {
        input_index: 1,
        modules: vec![ModuleEntry::new(
            ModulePath::from_dotted("A"),
            vec![fname("f", "A")],
        )],
    };
    let b = ModuleInterface {
        input_index: 2,
        modules: vec![ModuleEntry::new(
            ModulePath::from_dotted("B"),
            vec![fname("f", "B")],
        )],
    };
    assert_eq!(
        NameEnv::from_interfaces(&[a.clone(), b.clone()]),
        NameEnv::from_interfaces(&[b, a])
    );
}

#[test]
fn adr0052_module_path_round_trips_dotted_names() {
    let p = ModulePath::from_dotted("a.b.C");
    assert_eq!(p.0, vec!["a", "b", "C"]);
    assert_eq!(p.dotted(), "a.b.C");
    assert_eq!(ModulePath::from_dotted("").0, Vec::<String>::new());
}
