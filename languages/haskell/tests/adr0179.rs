//! ADR 0179: the interface tells which constructors a module does not export. The unit test
//! `adr0179_a2` in `src/program.rs` checks the base library.

use mimoid_hs::HaskellInterface;
use mimoid_hs::program::{HaskellCompileOptions, HaskellDataSig, compile_program_with_options};
use mimoid_lang_common::cli::SourceText;

/// The interface of the first of `modules`.
fn interface(modules: &[(&str, &str)]) -> HaskellInterface {
    let files: Vec<SourceText> = modules
        .iter()
        .map(|(name, text)| SourceText::utf8(format!("{name}.hs"), *text))
        .collect();
    compile_program_with_options(&files, &HaskellCompileOptions::default())
        .unwrap_or_else(|e| panic!("{e}"))
        .interface
}

fn data<'a>(interface: &'a HaskellInterface, name: &str) -> &'a HaskellDataSig {
    let found = interface.data_types.iter().find(|d| d.name == name);
    found.unwrap_or_else(|| panic!("no type '{name}'"))
}

/// The exported constructors, the declared ones, and whether some are hidden.
fn lists(d: &HaskellDataSig) -> (String, String, bool) {
    let names: Vec<&str> = d.constructors.iter().map(|c| c.name.as_str()).collect();
    (
        names.join(" "),
        d.declared_constructors.join(" "),
        d.has_hidden_constructors(),
    )
}

fn expect(exported: &str, declared: &str, is_hidden: bool) -> (String, String, bool) {
    (exported.to_owned(), declared.to_owned(), is_hidden)
}

#[test]
fn adr0179_i1_i2_i4_exports_and_declared_constructors() {
    let decl = "data T = Z Int | A Int | B Int";
    let gadt = "data T where { Z :: Int -> T; A, B :: Show a => a -> T }";
    let existential = "data T = Z Int | forall a. Show a => A a | B Int";
    for decl in [decl, gadt, existential] {
        for (exports, exported, is_hidden) in [
            ("(T(..))", "Z A B", false),
            ("", "Z A B", false),
            ("(T(A))", "A", true),
            ("(T(B, Z))", "Z B", true),
            ("(T)", "", true),
        ] {
            let i = interface(&[("M", &format!("module M {exports} where\n{decl}\n"))]);
            assert_eq!(
                lists(data(&i, "T")),
                expect(exported, "Z A B", is_hidden),
                "module M {exports} where {decl}"
            );
        }
    }

    let i = interface(&[(
        "M",
        "module M (V, W, Int) where\ndata V\nnewtype W = W Int\n",
    )]);
    assert_eq!(lists(data(&i, "V")), expect("", "", false));
    assert_eq!(lists(data(&i, "W")), expect("", "W", true));
    assert_eq!(lists(data(&i, "Int")), expect("", "", false));

    let i = interface(&[
        ("M", "module M (T(A)) where\nimport L\n"),
        ("L", &format!("module L (T(..)) where\n{decl}\n")),
    ]);
    assert_eq!(data(&i, "T").qualified_name, "L.T");
    assert_eq!(lists(data(&i, "T")), expect("A", "Z A B", true));
}

#[test]
fn adr0179_i3_same_constructor_name_in_two_types() {
    let i = interface(&[
        (
            "M",
            "module M (T, mkT, codeT, U(..), mkU) where\nimport X\nimport Y\n",
        ),
        (
            "X",
            "module X (T, mkT, codeT) where\ndata T = A Int | C Int\nmkT n = C n\n\
             codeT (A n) = 100 + n\ncodeT (C n) = 200 + n\n",
        ),
        (
            "Y",
            "module Y (U(..), mkU) where\ndata U = N | A Bool Int\nmkU n = A True n\n",
        ),
    ]);
    assert_eq!(lists(data(&i, "T")), expect("", "A C", true));
    assert_eq!(lists(data(&i, "U")), expect("N A", "N A", false));
}
