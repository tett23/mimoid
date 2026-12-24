//! Root ADR 0281: names that were the same symbol before are different functions.

use mimoid::frontend_ir::FrontendExpr;
use mimoid_lang_common::cli::compile_program;
use mimoid_scala3::lower::FRONTEND;
use std::collections::BTreeSet;
use std::path::Path;

#[test]
fn adr0281_i6_names_with_equal_old_symbols() {
    let src = r#"def `+?`(n: Int): Int = n + 1
def _plus_q(n: Int): Int = n + 2
def `a-b`(n: Int): Int = n + 3
def a_b(n: Int): Int = n + 4

@main def run(): Unit =
  println(`+?`(1))
  println(_plus_q(1))
  println(`a-b`(1))
  println(a_b(1))
"#;
    let mods = compile_program(&FRONTEND, &[(Path::new("p.scala"), src)]).expect("compile");
    let funcs: Vec<_> = mods.iter().flat_map(|m| &m.funcs).collect();
    let names: BTreeSet<&str> = funcs.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names.len(), funcs.len());
    for (name, added) in [("_0_pl_hk", 1), ("_plus_q", 2), ("_0a_mnb", 3), ("a_b", 4)] {
        let f = funcs.iter().find(|f| f.name == name).expect(name);
        let FrontendExpr::Prim { args, .. } = &f.body else {
            panic!("{name}: {:?}", f.body);
        };
        assert_eq!(args[1], FrontendExpr::IntLit(added), "{name}");
    }
}
