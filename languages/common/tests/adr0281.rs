//! ADR 0281: different names have different symbols.

use mimoid_lang_common::names::{
    ModulePath, derived_symbol, generated_symbol, qualified_symbol, symbol, symbol_name,
    symbol_part,
};
use std::collections::BTreeSet;

/// All names up to two characters, and of three characters from the ones that the encoding
/// treats in different ways.
fn names() -> Vec<String> {
    let few: Vec<char> = "xlpu_'01é".chars().collect();
    let mut all = few.clone();
    all.extend(
        (0x21..0x7f_u8)
            .map(char::from)
            .filter(|c| c.is_ascii_punctuation() && *c != '_' && *c != '\''),
    );
    let mut out: Vec<String> = all.iter().map(char::to_string).collect();
    for a in &all {
        out.extend(all.iter().map(|b| format!("{a}{b}")));
    }
    for a in &few {
        for b in &few {
            out.extend(few.iter().map(|c| format!("{a}{b}{c}")));
        }
    }
    out
}

fn modules() -> Vec<Vec<&'static str>> {
    let parts = ["A", "B", "A_", "_A", "A__B", "A'", "A_B", "x"];
    let mut out: Vec<Vec<&str>> = parts.iter().map(|p| vec![*p]).collect();
    for a in parts {
        out.extend(parts.iter().map(|b| vec![a, *b]));
    }
    out
}

struct Symbols(BTreeSet<String>);

impl Symbols {
    fn add(&mut self, symbol: String) {
        assert!(!symbol.is_empty() && !symbol.as_bytes()[0].is_ascii_digit());
        assert!(
            symbol
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_'),
            "{symbol}"
        );
        assert!(self.0.insert(symbol.clone()), "two names have '{symbol}'");
    }
}

#[test]
fn adr0281_i1_symbols_are_distinct() {
    let names = names();
    let mut parts = Symbols(BTreeSet::new());
    for n in &names {
        parts.add(symbol([n.as_str()]));
    }
    let mut all = Symbols(BTreeSet::new());
    for module in modules() {
        let base = symbol(module.iter().copied());
        for kind in ["lam1", "text1", "addr1", "dict1"] {
            all.add(derived_symbol(&base, kind));
        }
        for n in &names {
            // The name of a module and of a definition in it have the same spelling as the
            // module of both names, so the modules here have no name of `names`, except `x`.
            if n == "x" {
                continue;
            }
            let of_name = symbol(module.iter().copied().chain([n.as_str()]));
            for kind in ["pap1", "effects", "inner"] {
                all.add(derived_symbol(&of_name, kind));
            }
            all.add(of_name);
            let part = symbol_part(n);
            all.add(derived_symbol(&base, &format!("loc1_{part}")));
            all.add(derived_symbol(&base, &format!("match_{part}")));
        }
    }
}

#[test]
fn adr0281_i4_symbols_are_identifiers() {
    let mut symbols = Symbols(BTreeSet::new());
    for n in names() {
        symbols.add(symbol([n.as_str()]));
        assert_eq!(symbol_name(&symbol([n.as_str()])), n);
        assert_eq!(symbol_name(&symbol(["M", n.as_str()])), n);
    }
    // Without a module, as with an empty base.
    symbols.add(generated_symbol(&ModulePath::default(), 0, ""));
    symbols.add(derived_symbol("", "lam1"));
}

#[test]
fn adr0281_i5_plain_names_keep_their_symbols() {
    for (module, name, expected) in [
        ("Main", "foo_bar", "Main__foo_bar"),
        ("Data.Map", "lookup", "Data__Map__lookup"),
        ("Main", "x'", "Main__0x_q"),
        ("Main", "x_p", "Main__x_p"),
        ("Main", "%%", "Main__0_pc_pc"),
        ("A__B", "x", "_0A_u_uB__x"),
        ("A_", "x", "_0A_u__x"),
        ("k1", "a-b", "k1__0a_mnb"),
        ("a/b", "", "a__b__"),
        ("Main", "é", "Main__0_xe9z"),
    ] {
        let module = ModulePath::from_dotted(module);
        assert_eq!(qualified_symbol(&module, name), expected);
        if !name.is_empty() {
            assert_eq!(symbol_name(expected), name);
        }
    }
    let module = ModulePath::from_dotted("a.b");
    assert_eq!(generated_symbol(&module, 2, "go"), "a__b__1f2_go");
}
