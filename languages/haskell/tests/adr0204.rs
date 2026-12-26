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

const EXTS: (&str, &str) = (
    include_str!("fixtures/alex-happy/exts.txt"),
    include_str!("fixtures/alex-happy/exts.expected"),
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

/// The program with `MagicHash` and `GHC.Exts`.
fn hash_program(body: &str) -> String {
    format!("{{-# LANGUAGE MagicHash #-}}\nimport GHC.Exts\n{body}\n")
}

#[test]
fn adr0204_i5_negative_unboxed_literals() {
    assert_matches_ghc(PROGRAMS, |name| name.starts_with("negative-"));
    assert_matches_ghc(EXTS, |name| name == "negative-literals");
    let e = error_of(&hash_program(
        "main = let { n = 5#; (-) = (-#) } in print (I# (n -1#))",
    ));
    assert!(e.contains("Int#"), "{e}");
}

#[test]
fn adr0204_i5_files_without_magic_hash_are_unchanged() {
    let src = "infixl 6 #\n(#) :: Double -> Int -> Double\na # b = a * fromIntegral b\n\
        main = print (-1.5#2) >> print (3 -1)\n";
    assert_e2e_wasm_and_native(&compile(src).unwrap(), "-3.0\n2\n");
}

#[test]
fn adr0204_i6_addr_literal_bytes() {
    assert_matches_ghc(PROGRAMS, |name| name.starts_with("addr-"));
    assert_matches_ghc(EXTS, |name| name == "bytes-of-an-address");
    let e = error_of(&hash_program(
        r##"main = print (C# (indexCharOffAddr# "\x100"# 0#))"##,
    ));
    assert!(e.contains("must contain only characters <= '\\xFF'"), "{e}");
}

/// GHC reads the memory next to the bytes. The bytes here know their length.
#[test]
fn adr0204_i6_index_outside_the_bytes_has_one_value() {
    let src = hash_program(
        r##"main = print [I# (indexInt8OffAddr# "\x01\x02"# 2#), I# (indexInt16OffAddr# "\x01\x02"# (-1#)), I# (indexInt32OffAddr# "\x01\x80"# 0#)]"##,
    );
    let mods = compile(&src).unwrap();
    let expected = "[-1,-1,-32767]\n";
    assert_e2e_wasm_and_native(&mods, expected);
    assert_wasip1(&mods, expected);
}

#[test]
fn adr0204_i7_exts_operations() {
    // `narrow-and-negate` shows a tuple of four, which stage 3 of ADR 0197 adds.
    let others = ["index-", "tag-", "show-"];
    assert_matches_ghc(PROGRAMS, |name| others.iter().any(|p| name.starts_with(p)));
    let done = ["negative-literals", "bytes-of-an-address"];
    assert_matches_ghc(EXTS, |name| !done.contains(&name));
}

#[test]
fn adr0204_i7_undefined_inputs_have_one_value() {
    let src = hash_program(
        "f :: Int -> Int -> [Int]\n\
         f (I# a) (I# b) = [I# (quotInt# a b), I# (remInt# a b)]\n\
         g :: Word -> Word -> [Word]\n\
         g (W# a) (W# b) = [W# (quotWord# a b), W# (remWord# a b)]\n\
         h :: Int -> Int -> [Int]\n\
         h (I# a) (I# n) = [I# (uncheckedIShiftL# a n), I# (uncheckedIShiftRA# a n), I# (uncheckedIShiftRL# a n)]\n\
         main = print ([f 7 0, f minBound (-1), h 1 64, h (-8) 65], g 7 0)",
    );
    let mods = compile(&src).unwrap();
    let expected =
        "([[0,7],[-9223372036854775808,0],[1,1,1],[-16,-4,9223372036854775804]],[0,0])\n";
    assert_e2e_wasm_and_native(&mods, expected);
    assert_wasip1(&mods, expected);
}

#[test]
fn adr0204_i7_tag_to_enum_needs_an_enumeration() {
    for (body, message) in [
        (
            "main = print (tagToEnum# 0# :: Int)",
            "3:15: the result type",
        ),
        (
            "data T = A | B Int\nf = case tagToEnum# 0# of { A -> 1 ; B n -> n }\nmain = print f",
            "'Main.T'",
        ),
        (
            "f :: Int# -> a\nf x = tagToEnum# x\nmain = print (f 0# :: Bool)",
            "the result type",
        ),
        (
            "f :: Int# -> Bool\nf = tagToEnum#\nmain = print (f 0#)",
            "must be applied",
        ),
        (
            "f :: a -> Int\nf x = I# (dataToTag# x)\nmain = print (f True)",
            "the argument type",
        ),
    ] {
        let e = error_of(&hash_program(body));
        assert!(e.contains(message), "{body}: {e}");
    }
}

#[test]
fn adr0204_i7_unboxed_fraction_is_not_a_pattern() {
    let e = error_of(&hash_program(
        "main = case 1.5## of { 1.5## -> print 1 ; _ -> print 2 }",
    ));
    assert!(e.contains("'1.5##' cannot be a pattern"), "{e}");
}

/// A program that calls C reads C memory and the bytes of a literal with the same operations.
#[test]
fn adr0204_i7_index_reads_c_memory() {
    let (_, src) = sections(include_str!("fixtures/alex-happy/ffi.txt"))
        .next()
        .unwrap();
    let (_, expected) = sections(include_str!("fixtures/alex-happy/ffi.expected"))
        .next()
        .unwrap();
    let dir = std::env::temp_dir().join(format!("mimoid_adr0204_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (source, exe) = (dir.join("Main.hs"), dir.join("main"));
    std::fs::write(&source, src).unwrap();
    let built = std::process::Command::new(env!("CARGO_BIN_EXE_mimoid-hs"))
        .arg(&source)
        .arg("-o")
        .arg(&exe)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&built.stderr);
    assert!(built.status.success(), "{stderr}");
    let ran = std::process::Command::new(&exe).output().unwrap();
    let _ = std::fs::remove_dir_all(dir);
    assert_eq!(String::from_utf8_lossy(&ran.stdout), expected);
}

/// What alex 3.5.4.2 and happy 2.2 make of `calc/Lexer.x` and `calc/Parser.y`: with `alex -g`
/// and `happy -agc`, as cabal calls them, and with `alex` and `happy -a -g` (I8).
#[test]
fn adr0204_i8_calculator_with_and_without_ghc_tables() {
    macro_rules! file {
        ($name:literal) => {
            include_str!(concat!("fixtures/alex-happy/calc/", $name))
        };
    }
    for (lexer, parser) in [
        (file!("ghc/Lexer.hs"), file!("ghc/Parser.hs")),
        (file!("plain/Lexer.hs"), file!("plain/Parser.hs")),
    ] {
        let mods = compile_program(&[
            SourceText::utf8("Main.hs", file!("Main.hs")),
            SourceText::utf8("Lexer.hs", lexer),
            SourceText::utf8("Parser.hs", parser),
        ])
        .unwrap();
        assert_e2e_wasm_and_native(&mods, file!("expected.txt"));
        assert_wasip1(&mods, file!("expected.txt"));
    }
}
