//! ADR 0057: the shared type terms, unification and interface resolution.

use mimoid::frontend_ir::FrontendExpr;
use mimoid_lang_common::ir::Fresh;
use mimoid_lang_common::types::{
    Constraint, Dict, DictLayout, Instance, Interface, Literal, Quantity, ResolveError, Subst, Ty,
    dict_field, lower_dict, resolve, resolve_in, resolve_named, unify,
};
use std::collections::BTreeMap;

fn int() -> Ty {
    Ty::con("Int")
}

fn string() -> Ty {
    Ty::con("String")
}

fn list(t: Ty) -> Ty {
    Ty::app(Ty::con("List"), t)
}

fn sh(t: Ty) -> Constraint {
    Constraint {
        iface: "Sh".to_owned(),
        args: vec![t],
    }
}

fn inst(head: Ty, context: Vec<Constraint>, symbol: &str, named: Option<&str>) -> Instance {
    Instance {
        iface: "Sh".to_owned(),
        head: vec![head],
        context,
        symbol: symbol.to_owned(),
        named: named.map(ToOwned::to_owned),
    }
}

fn sh_instances() -> Vec<Instance> {
    vec![
        inst(int(), vec![], "shInt", None),
        inst(int(), vec![], "shRev", Some("rev")),
        inst(list(Ty::var("a")), vec![sh(Ty::var("a"))], "shList", None),
    ]
}

#[test]
fn adr0057_unify_solves_metavariables_through_applications() {
    let mut s = Subst::new();
    let a = s.fresh();
    let b = s.fresh();
    unify(
        &mut s,
        &Ty::arrow(a.clone(), list(b.clone())),
        &Ty::arrow(int(), list(string())),
    )
    .expect("unify");
    assert_eq!(s.apply(&a), int());
    assert_eq!(s.apply(&b), string());
}

#[test]
fn adr0057_unify_reports_constructor_mismatch() {
    let mut s = Subst::new();
    let err = unify(&mut s, &int(), &string()).expect_err("mismatch");
    assert!(err.contains("Int") && err.contains("String"), "{err}");
    assert!(unify(&mut s, &list(int()), &int()).is_err());
    assert!(unify(&mut s, &Ty::var("a"), &Ty::var("b")).is_err());
    assert!(unify(&mut s, &Ty::Lit(Literal::Int(1)), &Ty::Lit(Literal::Int(2))).is_err());
}

#[test]
fn adr0057_unify_occurs_check() {
    let mut s = Subst::new();
    let a = s.fresh();
    let err = unify(&mut s, &a, &list(a.clone())).expect_err("occurs check");
    assert!(err.contains("occurs"), "{err}");
}

#[test]
fn adr0057_undetermined_unifies_with_everything_and_solves_nothing() {
    let mut s = Subst::new();
    let a = s.fresh();
    unify(&mut s, &Ty::Undetermined, &int()).expect("undetermined");
    unify(&mut s, &list(Ty::Undetermined), &list(string())).expect("undetermined inside");
    unify(&mut s, &a, &Ty::Undetermined).expect("meta with undetermined");
    unify(&mut s, &a, &int()).expect("meta still free or undetermined");
}

#[test]
fn adr0057_dependent_pi_types_unify_up_to_binder_names() {
    let mut s = Subst::new();
    let pi = |n: &str| Ty::Pi {
        name: Some(n.to_owned()),
        implicit: false,
        quantity: Quantity::Zero,
        dom: Box::new(Ty::con("Nat")),
        cod: Box::new(Ty::apps(Ty::con("Vect"), vec![Ty::var(n), int()])),
    };
    unify(&mut s, &pi("n"), &pi("m")).expect("alpha-equivalent");
}

#[test]
fn adr0057_subst_vars_respects_dependent_binders() {
    let t = Ty::Pi {
        name: Some("a".to_owned()),
        implicit: true,
        quantity: Quantity::Zero,
        dom: Box::new(Ty::con("Type")),
        cod: Box::new(Ty::arrow(Ty::var("a"), Ty::var("b"))),
    };
    let map = BTreeMap::from([("a".to_owned(), int()), ("b".to_owned(), string())]);
    let Ty::Pi { cod, .. } = t.subst_vars(&map) else {
        panic!("pi");
    };
    assert_eq!(*cod, Ty::arrow(Ty::var("a"), string()));
}

#[test]
fn adr0057_encode_round_trips() {
    let t = Ty::Pi {
        name: Some("n".to_owned()),
        implicit: true,
        quantity: Quantity::One,
        dom: Box::new(Ty::apps(
            Ty::con("Main.P"),
            vec![Ty::Meta(3), Ty::Undetermined],
        )),
        cod: Box::new(Ty::arrow(
            Ty::Lit(Literal::Str("a:b(".to_owned())),
            Ty::Lit(Literal::Int(-4)),
        )),
    };
    assert_eq!(Ty::decode(&t.encode()), Some(t));
    assert_eq!(Ty::decode("C3:Int extra"), None);
}

#[test]
fn adr0057_resolve_picks_the_instance_by_type() {
    let s = Subst::new();
    let d = resolve(&sh_instances(), &s, &sh(int())).expect("Sh Int");
    assert_eq!(
        d,
        Dict::Instance {
            symbol: "shInt".to_owned(),
            args: vec![]
        }
    );
}

#[test]
fn adr0057_resolve_resolves_the_context_recursively() {
    let s = Subst::new();
    let d = resolve(&sh_instances(), &s, &sh(list(list(int())))).expect("Sh (List (List Int))");
    let leaf = Dict::Instance {
        symbol: "shInt".to_owned(),
        args: vec![],
    };
    let inner = Dict::Instance {
        symbol: "shList".to_owned(),
        args: vec![leaf],
    };
    assert_eq!(
        d,
        Dict::Instance {
            symbol: "shList".to_owned(),
            args: vec![inner]
        }
    );
}

#[test]
fn adr0057_resolve_reports_missing_and_undetermined_instances() {
    let mut s = Subst::new();
    assert_eq!(
        resolve(&sh_instances(), &s, &sh(string())),
        Err(ResolveError::NoInstance(sh(string())))
    );
    let m = s.fresh();
    assert!(matches!(
        resolve(&sh_instances(), &s, &sh(m.clone())),
        Err(ResolveError::Undetermined(_))
    ));
    assert!(matches!(
        resolve(&sh_instances(), &s, &sh(Ty::Undetermined)),
        Err(ResolveError::Undetermined(_))
    ));
    unify(&mut s, &m, &int()).expect("solve");
    assert!(resolve(&sh_instances(), &s, &sh(m)).is_ok());
}

#[test]
fn adr0057_named_instances_are_not_candidates() {
    let s = Subst::new();
    let only_named = vec![inst(int(), vec![], "shRev", Some("rev"))];
    assert!(matches!(
        resolve(&only_named, &s, &sh(int())),
        Err(ResolveError::NoInstance(_))
    ));
    let d = resolve_named(
        &sh_instances(),
        &BTreeMap::new(),
        &[],
        &s,
        "rev",
        &sh(int()),
    )
    .expect("named");
    assert_eq!(
        d,
        Dict::Instance {
            symbol: "shRev".to_owned(),
            args: vec![]
        }
    );
    assert!(matches!(
        resolve_named(
            &sh_instances(),
            &BTreeMap::new(),
            &[],
            &s,
            "nope",
            &sh(int())
        ),
        Err(ResolveError::UnknownNamed(_))
    ));
}

#[test]
fn adr0057_givens_and_their_parents_are_used_first() {
    let s = Subst::new();
    let ord = Interface {
        name: "Ord".to_owned(),
        params: vec!["a".to_owned()],
        supers: vec![Constraint {
            iface: "Eq".to_owned(),
            args: vec![Ty::var("a")],
        }],
        methods: vec![],
    };
    let ifaces = BTreeMap::from([("Ord".to_owned(), ord)]);
    let givens = vec![
        sh(Ty::var("a")),
        Constraint {
            iface: "Ord".to_owned(),
            args: vec![Ty::var("b")],
        },
    ];
    let d = resolve_in(&sh_instances(), &ifaces, &givens, &s, &sh(Ty::var("a"))).expect("given");
    assert_eq!(d, Dict::Param(0));
    let d = resolve_in(
        &sh_instances(),
        &ifaces,
        &givens,
        &s,
        &sh(list(Ty::var("a"))),
    )
    .expect("instance over a given");
    assert_eq!(
        d,
        Dict::Instance {
            symbol: "shList".to_owned(),
            args: vec![Dict::Param(0)]
        }
    );
    let eq_b = Constraint {
        iface: "Eq".to_owned(),
        args: vec![Ty::var("b")],
    };
    let d = resolve_in(&sh_instances(), &ifaces, &givens, &s, &eq_b).expect("parent");
    assert_eq!(
        d,
        Dict::Super {
            of: Box::new(Dict::Param(1)),
            iface: "Ord".to_owned(),
            index: 0
        }
    );
}

#[test]
fn adr0057_dictionaries_lower_to_calls_and_fields() {
    let mut fresh = Fresh::with_prefix("t_");
    let layout = |i: &str| {
        (i == "Ord").then(|| DictLayout {
            tag: 7,
            ctor: "MkOrd".to_owned(),
            arity: 2,
        })
    };
    let d = Dict::Instance {
        symbol: "shList".to_owned(),
        args: vec![Dict::Param(0)],
    };
    let e = lower_dict(&d, &["dict0".to_owned()], &layout, &mut fresh);
    let FrontendExpr::App { func, args, .. } = &e else {
        panic!("app");
    };
    assert_eq!(func, "shList");
    assert!(matches!(&args[0], FrontendExpr::Var(v) if v == "dict0"));
    let sup = Dict::Super {
        of: Box::new(Dict::Param(0)),
        iface: "Ord".to_owned(),
        index: 0,
    };
    let e = lower_dict(&sup, &["dict0".to_owned()], &layout, &mut fresh);
    let FrontendExpr::Case { alts, .. } = &e else {
        panic!("case");
    };
    assert_eq!(alts[0].tag, 7);
    assert_eq!(alts[0].bindings.len(), 2);
    let l = layout("Ord").expect("layout");
    let e = dict_field(FrontendExpr::Var("d".to_owned()), &l, 1, &mut fresh);
    let FrontendExpr::Case { alts, .. } = &e else {
        panic!("case");
    };
    assert!(matches!(&alts[0].body, FrontendExpr::Var(v) if *v == alts[0].bindings[1]));
}
