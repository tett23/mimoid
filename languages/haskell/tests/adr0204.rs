//! ADR 0204: the Haskell that alex and happy write. The `.expected` files in
//! `fixtures/alex-happy` hold the output of GHC 9.10.3 with `-O0`.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_hs::cpp::preprocess;
use mimoid_hs::lower::parse_module;
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::{assert_e2e_wasm_and_native, assert_wasip1};
use mimoid_lang_common::peghs::CstNode;

const PROGRAMS: (&str, &str) = (
    include_str!("fixtures/alex-happy/programs.txt"),
    include_str!("fixtures/alex-happy/programs.expected"),
);
const LAYOUT: (&str, &str) = (
    include_str!("fixtures/alex-happy/layout.txt"),
    include_str!("fixtures/alex-happy/layout.expected"),
);
const MACROS: (&str, &str) = (
    include_str!("fixtures/alex-happy/macros.txt"),
    include_str!("fixtures/alex-happy/macros.expected"),
);

fn compile(src: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&[SourceText::utf8("Main.hs", src)])
}

fn error_of(src: &str) -> String {
    compile(src).expect_err("the source should be an error")
}

/// The parts of a file whose headers are the lines that start with `@@`.
fn sections(file: &str) -> impl Iterator<Item = (&str, &str)> {
    file.split("@@")
        .skip(1)
        .map(|s| s.split_once('\n').expect("a header and a body"))
}

/// Run the programs that `is_wanted` chooses, and compare their output with that of GHC.
fn assert_matches_ghc((programs, outputs): (&str, &str), is_wanted: impl Fn(&str) -> bool) {
    let mut ran = 0;
    for ((name, src), (output_name, output)) in sections(programs).zip(sections(outputs)) {
        assert_eq!(name, output_name);
        if !is_wanted(name) {
            continue;
        }
        let mods = compile(src).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_e2e_wasm_and_native(&mods, output);
        assert_wasip1(&mods, output);
        ran += 1;
    }
    assert!(ran > 0);
}

#[test]
fn adr0204_i1_newlines_inside_braces() {
    assert_matches_ghc(PROGRAMS, |name| name.starts_with("brace-"));
    assert_matches_ghc(LAYOUT, |name| name != "layout-without-braces");
}

/// The rules and the tokens of a tree, without their places.
fn shape(node: &CstNode, out: &mut String) {
    out.push_str(&node.kind);
    out.push('(');
    if node.is_token {
        out.push_str(&node.text);
    }
    for child in &node.children {
        shape(child, out);
    }
    out.push(')');
}

#[test]
fn adr0204_i1_random_newlines_inside_braces_keep_the_tree() {
    let tokens = "main = do { let { f x | x > 0 = y | otherwise = 0 where { y = x + 1 ; z = 2 } \
        ; g = \\ n -> case n of { 1 -> f 2 ; m | even m , m > 3 -> m where { k = 1 } ; _ -> 3 } } \
        ; a <- return ( f 1 ) ; if a == 2 then print ( g a ) else return ( ) \
        ; print [ b | b <- [ 1 .. a ] , let { c = b } , c > 1 ] ; print ( let { d = 1 } in d ) }";
    let tokens: Vec<&str> = tokens.split_whitespace().collect();
    let tree = |src: &str| {
        let mut out = String::new();
        shape(
            &parse_module(src).unwrap_or_else(|e| panic!("{e}\n{src}")),
            &mut out,
        );
        out
    };
    let expected = tree(&tokens.join(" "));
    let mut state = 0x9e37_79b9_u32;
    let mut random = |n: u32| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state % n
    };
    for _ in 0..200 {
        let mut src = String::new();
        // The braces start after the four tokens `main = do {`.
        for (i, token) in tokens.iter().enumerate() {
            src.push_str(token);
            if i >= 3 && random(3) == 0 {
                src.push('\n');
                src.push_str(&" ".repeat(random(12) as usize));
            } else {
                src.push(' ');
            }
        }
        assert_eq!(tree(&src), expected, "{src}");
    }
}

#[test]
fn adr0204_i1_missing_semicolon_is_an_error() {
    for src in [
        "main = print (let { a = 1\nb = 2 } in a)\n",
        "main = do { print 1\nprint 2 }\n",
        "f x = case x of { 1 -> 2\n_ -> 3 }\nmain = print (f 1)\n",
    ] {
        let e = error_of(src);
        assert!(!e.is_empty(), "{src}: {e}");
    }
}

#[test]
fn adr0204_i2_layout_blocks_are_unchanged() {
    assert_matches_ghc(LAYOUT, |name| name == "layout-without-braces");
}

#[test]
fn adr0204_i3_macro_arguments_match_ghc() {
    assert_matches_ghc(PROGRAMS, |name| name.starts_with("cpp-"));
    assert_matches_ghc(MACROS, |_| true);
}

fn expand(body: &str) -> Result<String, String> {
    let head = "{-# LANGUAGE CPP #-}\n#define FST(x,y) x\n#define ID(x) x\n#define Z() 5\n";
    preprocess(&format!("{head}{body}"), None)
        .map(|out| out.lines().skip(4).collect::<Vec<_>>().join("\n"))
}

#[test]
fn adr0204_i3_wrong_macro_calls_are_errors() {
    for (call, message) in [
        (
            "FST([1,2],3)",
            "'FST' takes 2 arguments, but the call has 3",
        ),
        (
            "FST(1 {- , -}, 2)",
            "'FST' takes 2 arguments, but the call has 3",
        ),
        ("FST(1)", "'FST' takes 2 arguments, but the call has 1"),
        ("Z(1)", "'Z' takes 0 arguments, but the call has 1"),
        ("FST(1,\n2\n", "'FST' has no closing ')'"),
    ] {
        let e = expand(&format!("x = {call}\n")).expect_err(call);
        assert!(e.contains(message), "{call}: {e}");
    }
    // GHC takes the prime for the start of a character literal.
    assert_eq!(expand("a = FST(x', 2)").as_deref(), Ok("a = x'"));
}

#[test]
fn adr0204_i4_line_numbers_after_multi_line_calls() {
    let out = expand("a = FST(1,\n  2\n ) + ID(\n3)\nb = 4").unwrap();
    assert_eq!(out, "a = 1 + 3\n\n\n\nb = 4");
    let src = "{-# LANGUAGE CPP #-}\n#define ADD(a,b) ((a) + (b))\n\
        x = ADD(1,\n    2)\ny = 3\n";
    let text = preprocess(src, None).unwrap();
    let tree = parse_module(&text).unwrap();
    let decls = tree.child_rule("Block").unwrap().child_rules("TopDecl");
    assert_eq!(decls[1].span.start.line, 5, "{text}");
}
