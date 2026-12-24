//! ADR 0272: the functions of a module have different names.

#[path = "support/adr0170_cases.rs"]
mod cases;

use cases::{entry, module};
use mimoid_ir::frontend_ir::{FrontendExpr, FrontendFunc};

fn func(name: &str, value: i64) -> FrontendFunc {
    let mut f = entry(FrontendExpr::IntLit(value));
    f.name = name.to_owned();
    f
}

#[test]
fn adr0272_i4_function_names_are_unique() {
    for value in [0, 1] {
        let twice = module(vec![func("f", 0), func("f", value)]);
        assert_eq!(
            twice.validate(),
            Err("func 'f' is defined twice".to_owned())
        );
        // Linking merges equal functions, so the check before it accepts them.
        assert_eq!(twice.validate_structural(), Ok(()));
    }
    let distinct = module(vec![func("f", 0), func("g", 0)]);
    assert_eq!(distinct.validate(), Ok(()));
}
