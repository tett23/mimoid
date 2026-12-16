//! ADR 0056: nested modules, `include` and the helpers for nested lookup in `NameEnv`.

use mimoid_lang_common::names::{
    ExportedName, ModuleEntry, ModuleInterface, ModulePath, NameEnv, NameKind, qualified_symbol,
};

fn p(s: &str) -> ModulePath {
    ModulePath::from_dotted(s)
}

fn fname(name: &str, module: &str) -> ExportedName {
    ExportedName {
        name: name.to_owned(),
        symbol: qualified_symbol(&p(module), name),
        kind: NameKind::Function { arity: 1 },
        public: true,
    }
}

fn including(path: &str, names: Vec<ExportedName>, includes: &[&str]) -> ModuleEntry {
    ModuleEntry {
        includes: includes.iter().map(|s| p(s)).collect(),
        ..ModuleEntry::new(p(path), names)
    }
}

fn iface(input_index: usize, modules: Vec<ModuleEntry>) -> ModuleInterface {
    ModuleInterface {
        input_index,
        modules,
    }
}

fn symbol_of(env: &NameEnv, module: &str, name: &str) -> Option<String> {
    env.lookup_public(&p(module), name)
        .map(|n| n.symbol.clone())
}

#[test]
fn adr0056_i5_included_names_keep_their_symbols_through_chains() {
    let env = NameEnv::from_interfaces(&[
        iface(0, vec![including("Cur", vec![fname("own", "Cur")], &["B"])]),
        iface(1, vec![including("B", vec![fname("g", "B")], &["A"])]),
        iface(2, vec![ModuleEntry::new(p("A"), vec![fname("f", "A")])]),
    ]);
    assert_eq!(symbol_of(&env, "Cur", "f").as_deref(), Some("A__f"));
    assert_eq!(symbol_of(&env, "Cur", "g").as_deref(), Some("B__g"));
    assert_eq!(symbol_of(&env, "Cur", "own").as_deref(), Some("Cur__own"));
    assert_eq!(symbol_of(&env, "B", "f").as_deref(), Some("A__f"));
}

#[test]
fn adr0056_i5_own_name_wins_and_private_names_are_not_included() {
    let hidden = ExportedName {
        public: false,
        ..fname("h", "A")
    };
    let env = NameEnv::from_interfaces(&[
        iface(0, vec![including("Cur", vec![fname("f", "Cur")], &["A"])]),
        iface(
            1,
            vec![ModuleEntry::new(p("A"), vec![fname("f", "A"), hidden])],
        ),
    ]);
    assert_eq!(symbol_of(&env, "Cur", "f").as_deref(), Some("Cur__f"));
    assert!(env.lookup(&p("Cur"), "h").is_none());
}

#[test]
fn adr0056_i5_include_cycles_terminate_and_unknown_includes_are_ignored() {
    let env = NameEnv::from_interfaces(&[
        iface(
            0,
            vec![including("A", vec![fname("f", "A")], &["B", "Nope"])],
        ),
        iface(1, vec![including("B", vec![fname("g", "B")], &["A"])]),
    ]);
    assert_eq!(symbol_of(&env, "A", "g").as_deref(), Some("B__g"));
    assert_eq!(symbol_of(&env, "B", "f").as_deref(), Some("A__f"));
    assert!(!env.has_module(&p("Nope")));
}

#[test]
fn adr0056_i7_includes_do_not_depend_on_interface_order() {
    let a = iface(0, vec![including("Cur", vec![], &["B"])]);
    let b = iface(1, vec![including("B", vec![fname("g", "B")], &["A"])]);
    let c = iface(2, vec![ModuleEntry::new(p("A"), vec![fname("f", "A")])]);
    let first = NameEnv::from_interfaces(&[a.clone(), b.clone(), c.clone()]);
    assert_eq!(
        first,
        NameEnv::from_interfaces(&[c.clone(), a.clone(), b.clone()])
    );
    assert_eq!(first, NameEnv::from_interfaces(&[b, c, a]));
}

#[test]
fn adr0056_i2_lookup_in_chain_searches_innermost_first() {
    let env = NameEnv::from_interfaces(&[iface(
        0,
        vec![
            ModuleEntry::new(p("Cur"), vec![fname("f", "Cur"), fname("g", "Cur")]),
            ModuleEntry::new(p("Cur.A"), vec![fname("f", "Cur.A")]),
        ],
    )]);
    let any = |_: &NameKind| true;
    let (m, n) = env.lookup_in_chain(&p("Cur.A"), "f", any).expect("f");
    assert_eq!((m, n.symbol.as_str()), (p("Cur.A"), "Cur__A__f"));
    let (m, n) = env.lookup_in_chain(&p("Cur.A"), "g", any).expect("g");
    assert_eq!((m, n.symbol.as_str()), (p("Cur"), "Cur__g"));
    assert!(env.lookup_in_chain(&p("Cur.A"), "h", any).is_none());
}

#[test]
fn adr0056_i3_find_nested_module_searches_from_current_outward() {
    let env = NameEnv::from_interfaces(&[iface(
        0,
        vec![
            ModuleEntry::new(p("Cur"), vec![]),
            ModuleEntry::new(p("Cur.B"), vec![]),
            ModuleEntry::new(p("Cur.A"), vec![]),
            ModuleEntry::new(p("Cur.A.B"), vec![]),
            ModuleEntry::new(p("B"), vec![]),
        ],
    )]);
    let q = |s: &str| p(s).0;
    assert_eq!(
        env.find_nested_module(&p("Cur.A"), &q("B")),
        Some(p("Cur.A.B"))
    );
    assert_eq!(env.find_nested_module(&p("Cur"), &q("B")), Some(p("Cur.B")));
    assert_eq!(
        env.find_nested_module(&p("Cur.A"), &q("A.B")),
        Some(p("Cur.A.B"))
    );
    assert_eq!(env.find_nested_module(&p("Other"), &q("B")), None);
    assert_eq!(
        p("Cur.A.B").ancestors().collect::<Vec<_>>(),
        vec![p("Cur.A.B"), p("Cur.A"), p("Cur")]
    );
}

#[test]
fn adr0056_i3_find_nested_module_does_not_match_enclosing_module_itself() {
    let env = NameEnv::from_interfaces(&[iface(
        0,
        vec![
            ModuleEntry::new(p("Stdlib"), vec![]),
            ModuleEntry::new(p("Import0"), vec![]),
            ModuleEntry::new(p("Import0.Stdlib"), vec![]),
            ModuleEntry::new(p("Import0.Stdlib.Atomic"), vec![]),
        ],
    )]);
    let q = |s: &str| p(s).0;
    assert_eq!(
        env.find_nested_module(&p("Import0.Stdlib"), &q("Stdlib")),
        None
    );
    assert_eq!(
        env.find_nested_module(&p("Import0.Stdlib.Atomic"), &q("Stdlib.Atomic")),
        None
    );
}

#[test]
fn adr0056_i6_auto_open_children_are_listed() {
    let auto = |s: &str| ModuleEntry {
        auto_open: true,
        ..ModuleEntry::new(p(s), vec![])
    };
    let env = NameEnv::from_interfaces(&[iface(
        0,
        vec![
            ModuleEntry::new(p("N"), vec![]),
            auto("N.X"),
            ModuleEntry::new(p("N.Y"), vec![]),
            auto("N.Y.Z"),
        ],
    )]);
    assert_eq!(env.auto_open_children(&p("N")), vec![&p("N.X")]);
    assert_eq!(env.auto_open_children(&p("N.Y")), vec![&p("N.Y.Z")]);
}
