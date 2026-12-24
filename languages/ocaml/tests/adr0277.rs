//! ADR 0277: mutable record fields, and an error for the forms the lowering does not know.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_lang_common::cli::{SourceText, compile_program, with_compile_stack};
use mimoid_lang_common::harness::{assert_e2e_without_and_with_optimization, assert_wasip1};
use mimoid_ocaml::gate::unsupported_forms;
use mimoid_ocaml::lower::{FRONTEND, parse};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

fn try_compile(source: &str) -> Result<Vec<FrontendCoreModule>, String> {
    let sources = [SourceText::utf8("main.ml", source)];
    compile_program(&FRONTEND, &sources)
}

fn assert_prints(source: &str, expected: &str) {
    let mods = try_compile(source).expect("compile OCaml");
    assert_e2e_without_and_with_optimization(&mods, expected);
    assert_wasip1(&mods, expected);
}

fn error_of(source: &str) -> String {
    match try_compile(source) {
        Ok(_) => panic!("no error for {source}"),
        Err(e) => e,
    }
}

const T: &str = "type t = { mutable c : int; d : int }\nlet a = { c = 1; d = 2 }\n";

fn with_t(body: &str) -> String {
    format!("{T}{body}\n")
}

#[test]
fn adr0277_i1_assignment_changes_the_record() {
    assert_prints(
        &with_t(
            "let () = a.c <- 5; print_int a.c\n\
             let () = let b = a in b.c <- 6; print_int a.c; print_int b.d\n\
             let () = a.c <- a.c + 1; print_int a.c",
        ),
        "5627",
    );
    assert_prints(
        "type i = { mutable x : int }\ntype o = { i : i; mutable j : i }\n\
         type v = A of { mutable x : int } | B\n\
         let () =\n\
         \x20 let b = { i = { x = 1 }; j = { x = 2 } } in\n\
         \x20 b.i.x <- 4; b.j.x <- 5; print_int b.i.x; print_int b.j.x;\n\
         \x20 b.j <- { x = 6 }; print_int b.j.x;\n\
         \x20 match A { x = 1 } with A r -> r.x <- 7; print_int r.x | B -> ()\n",
        "4567",
    );
    // The record is evaluated before the value.
    assert_prints(
        &with_t("let () = (print_string \"b\"; a).c <- (print_string \"v\"; 5); print_int a.c"),
        "bv5",
    );
}

#[test]
fn adr0277_i2_copies_do_not_share_mutable_fields() {
    assert_prints(
        &with_t(
            "let () =\n\
             \x20 let b = { a with d = 3 } in\n\
             \x20 b.c <- 5; print_int a.c; print_int b.c;\n\
             \x20 a.c <- 7; print_int a.c; print_int b.c; print_int b.d",
        ),
        "15753",
    );
}

#[test]
fn adr0277_i3_records_without_mutable_fields_have_no_cells() {
    let source = |field: &str| {
        format!(
            "type p = {{ {field} : int; y : int; z : int }}\n\
             let rec go p n = if n = 0 then p.x + p.y + p.z else go {{ p with x = p.y; y = n }} (n - 1)\n\
             let () = print_int (go {{ x = 1; y = 2; z = 3 }} 10)\n"
        )
    };
    let text = |s: &str| format!("{:?}", try_compile(s).expect("compile")[0]);
    assert!(!text(&source("x")).contains("RefNew"));
    assert!(text(&source("mutable x")).contains("RefNew"));
    assert_prints(&source("x"), "6");
    assert_prints(&source("mutable x"), "6");
}

#[test]
fn adr0277_i4_physical_equality_of_mutable_records() {
    assert_prints(
        &with_t(
            "let p b = print_int (if b then 1 else 0)\n\
             let () =\n\
             \x20 let b = a in\n\
             \x20 p (a == a); p (a == b); p (a == { c = 1; d = 2 }); b.c <- 3; p (a == b);\n\
             \x20 p (a == { a with d = 2 })",
        ),
        "11010",
    );
}

#[test]
fn adr0277_i5_patterns_read_the_field_once() {
    assert_prints(
        &with_t(
            "let () = print_int (match a with { c; _ } -> a.c <- 9; c); print_int a.c\n\
             let () = print_int (match a with { c = 1; _ } -> 1 | { c = 9; d } -> d | _ -> 0)\n\
             let f { c = x; _ } = a.c <- 4; x\n\
             let () = print_int (f a); print_int a.c\n\
             let () = print_int (match a with { c; _ } when (a.c <- 8; c = 4) -> c | _ -> 0)",
        ),
        "192944",
    );
}

#[test]
fn adr0277_i6_bad_assignments_are_errors() {
    assert_eq!(
        error_of(&with_t("let () = a.d <- 3")),
        "main.ml:3:10: unsupported assignment `a.d <- 3`"
    );
    assert_eq!(
        error_of(&with_t("let () = a.zz <- 3\nlet f () = a.d <- 4")),
        "main.ml:3:10: unsupported assignment `a.zz <- 3`\n\
         main.ml:4:12: unsupported assignment `a.d <- 4`"
    );
}

/// A program for each form that is an error, the position, and the form.
const FORMS: &[(&str, &str, &str)] = &[
    ("let f () = lazy 4", "1:12", "lazy expression `lazy 4`"),
    (
        "let f () = let* a = 1 in a",
        "1:12",
        "binding operator `let* a = 1 in a`",
    ),
    ("let x = `A", "1:9", "polymorphic variant `` `A ``"),
    ("let x = `A 1", "1:9", "polymorphic variant `` `A 1 ``"),
    (
        "let f x = match x with `A -> 1",
        "1:24",
        "polymorphic variant `` `A ``",
    ),
    (
        "let f x = match x with `A 1 -> 1",
        "1:24",
        "polymorphic variant `` `A 1 ``",
    ),
    (
        "let f x = match x with #t -> 1",
        "1:24",
        "polymorphic variant `#t`",
    ),
    ("let f x = x#m", "1:11", "method call `x#m`"),
    ("let x = object end", "1:9", "object `object end`"),
    ("let f () = new c", "1:12", "object `new c`"),
    ("let f x = {< x = 1 >}", "1:11", "object `{< x = 1 >}`"),
    ("let x = [%foo 1]", "1:9", "extension `[%foo 1]`"),
    (
        "let f x = match%foo x with _ -> 1",
        "1:11",
        "extension `match%foo x with _ -> 1`",
    ),
    ("let f () = (); %foo ()", "", "extension"),
    (
        "let f () = let%foo x = 1 in x",
        "1:12",
        "extension `let%foo x = 1`",
    ),
    (
        "let f x = match x with [%foo] -> 1",
        "1:24",
        "extension `[%foo]`",
    ),
    ("let f x = x.%(1)", "1:11", "index operator `x.%(1)`"),
    ("let f x = x.{1}", "1:11", "bigarray index `x.{1}`"),
    ("let x = ~a:1, 2", "1:9", "labeled tuple `~a:1`"),
    ("let f a = ~a, 2", "1:11", "labeled tuple `~a`"),
    (
        "let f a = ~(a : int), 2",
        "1:11",
        "labeled tuple `~(a : int)`",
    ),
    ("let f g a = g ~a", "1:15", "labeled argument `~a`"),
    ("let f g a = g ?a", "1:15", "labeled argument `?a`"),
    (
        "let f g a = g ~(a : int)",
        "1:15",
        "labeled argument `~(a : int)`",
    ),
    (
        "let f x = match x with 'a'..'z' -> 1",
        "1:24",
        "range pattern `'a'..'z'`",
    ),
    (
        "let f x = match x with 1.5 -> 1",
        "1:24",
        "float pattern `1.5`",
    ),
    (
        "let f x = match x with -1.5 -> 1",
        "1:24",
        "float pattern `-1.5`",
    ),
    (
        "let f x = match x with [|a; b|] -> a + b",
        "1:24",
        "array pattern `[|a; b|]`",
    ),
    (
        "let f x = match x with [||] -> 1",
        "1:24",
        "array pattern `[||]`",
    ),
    (
        "let f x = match x with exception Not_found -> 1",
        "1:24",
        "exception pattern `exception Not_found`",
    ),
    (
        "let f x = match x with effect E, k -> 1",
        "1:24",
        "effect pattern `effect E, k`",
    ),
    (
        "let f x = match x with lazy y -> y",
        "1:24",
        "lazy pattern `lazy y`",
    ),
    (
        "let f x = match x with (~a, ..) -> a",
        "1:25",
        "partial tuple pattern `~a, ..`",
    ),
    (
        "let f x = match x with (a, b, ..) -> a",
        "1:25",
        "partial tuple pattern `a, b, ..`",
    ),
    (
        "let f x = match x with (~a:1, b) -> b",
        "1:25",
        "labeled tuple pattern `~a:1`",
    ),
    (
        "let f x = match x with (~a, b) -> b",
        "1:25",
        "labeled tuple pattern `~a`",
    ),
    (
        "let f x = match x with (~(a : int), b) -> b",
        "1:25",
        "labeled tuple pattern `~(a : int)`",
    ),
    ("let x = { zz = 1 }", "1:9", "record `{ zz = 1 }`"),
    (
        "type r = { a : int; b : int }\nlet x = { a = 1 }",
        "2:9",
        "record `{ a = 1 }`",
    ),
    (
        "type r = { a : int; b : int }\nlet f x = { x with zz = 1 }",
        "2:11",
        "record `{ x with zz = 1 }`",
    ),
    (
        "let f x = match x with { zz = 1 } -> 1",
        "1:24",
        "record pattern `{ zz = 1 }`",
    ),
    ("let f x = x.zz", "1:11", "field access `x.zz`"),
];

/// The message of an entry of [`FORMS`]. The table writes a quote with a backquote inside
/// as Markdown does; the message does not.
fn message(at: &str, form: &str) -> String {
    let form = form.replace("`` ", "`").replace(" ``", "`");
    format!("main.ml:{at}: unsupported {form}")
}

#[test]
fn adr0277_i7_unsupported_forms_are_errors() {
    for (source, at, form) in FORMS {
        let got = error_of(source);
        if at.is_empty() {
            assert!(
                got.contains(&format!("unsupported {form} ")),
                "{source}: {got}"
            );
        } else {
            assert!(
                got.lines().any(|l| l == message(at, form)),
                "{source}\n got {got}\nwant {}",
                message(at, form)
            );
        }
    }
    // All of them, in the order written, and no more than 60 characters of each.
    let long = "x + ".repeat(30);
    assert_eq!(
        error_of(&format!(
            "let f x = lazy ({long}1)\nlet g x =\n  x.zz + (match x with\n    1.5 -> 1)\nlet h a = f ~a"
        )),
        format!(
            "main.ml:1:11: unsupported lazy expression `lazy ({}`\n\
             main.ml:3:3: unsupported field access `x.zz`\n\
             main.ml:4:5: unsupported float pattern `1.5`\n\
             main.ml:5:13: unsupported labeled argument `~a`",
            &long[..54]
        )
    );
    assert_prints(
        "module M = struct let k = 3 end\n\
         let f ~a = a\n\
         let () = print_int (4 : int); begin end; print_int M.(k); print_int (f ~a:5)\n\
         let () = print_int (match [], () with M.[], M.() -> 6 | _ -> 7)\n",
        "4356",
    );
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Known {
    /// The lowering knows the alternative.
    Yes,
    /// The alternative is an error of this form.
    No(&'static str),
}
use Known::{No, Yes};

/// Every alternative of the rules for expressions and patterns.
const ALTERNATIVES: &[(&str, &[(&str, Known)])] = &[
    (
        "SeqExpr",
        &[
            ("Expr Semi Percent AttrId SeqExpr", No("extension")),
            ("Expr Semi SeqExpr", Yes),
            ("Expr Semi?", Yes),
        ],
    ),
    (
        "Expr",
        &[
            ("SimpleExpr LArrow Expr", Yes),
            ("TupleExpr ColonEq Expr", Yes),
            ("TupleExpr", Yes),
        ],
    ),
    (
        "TupleExpr",
        &[("TupleElem (Comma TupleElem)+", Yes), ("OrExpr", Yes)],
    ),
    (
        "TupleElem",
        &[
            ("LabelTok Sp SimpleExpr", No("labeled tuple")),
            ("Tilde LP Lid TypeConstraint RP", No("labeled tuple")),
            ("Tilde Lid", No("labeled tuple")),
            ("OrExpr", Yes),
        ],
    ),
    (
        "AppCore",
        &[
            ("OpenExpr", Yes),
            ("K<'assert'> ExtAttrs SimpleExpr", Yes),
            ("K<'lazy'> ExtAttrs SimpleExpr", No("lazy expression")),
            ("ConstrLongident SimpleExpr", Yes),
            ("Tag SimpleExpr", No("polymorphic variant")),
            ("SimpleExpr LabeledArg+", Yes),
            ("SimpleExpr", Yes),
        ],
    ),
    (
        "OpenExpr",
        &[
            ("KLet ExtAttrs LocalStructureItem K<'in'> SeqExpr", Yes),
            ("LetBindings K<'in'> SeqExpr", Yes),
            (
                "LetOpTok Sp LetopBindings K<'in'> SeqExpr",
                No("binding operator"),
            ),
            ("K<'function'> ExtAttrs MatchCases", Yes),
            (
                "K<'fun'> ExtAttrs FunParams (Colon AtomicType)? Arrow FunBody",
                Yes,
            ),
            ("K<'match'> ExtAttrs SeqExpr K<'with'> MatchCases", Yes),
            ("K<'try'> ExtAttrs SeqExpr K<'with'> MatchCases", Yes),
            (
                "K<'if'> ExtAttrs SeqExpr K<'then'> Expr (K<'else'> Expr)?",
                Yes,
            ),
            ("K<'while'> ExtAttrs SeqExpr K<'do'> SeqExpr K<'done'>", Yes),
            (
                "K<'for'> ExtAttrs Pattern Eq SeqExpr (K<'to'> / K<'downto'>) SeqExpr K<'do'> SeqExpr K<'done'>",
                Yes,
            ),
        ],
    ),
    (
        "LabeledArg",
        &[
            ("LabelTok Sp SimpleExpr", Yes),
            ("Tilde LP Lid TypeConstraint RP", No("labeled argument")),
            ("Tilde Lid", No("labeled argument")),
            ("OptLabelTok Sp SimpleExpr", Yes),
            ("Question Lid", No("labeled argument")),
            ("SimpleExpr", Yes),
        ],
    ),
    (
        "SimpleExpr",
        &[
            ("SimpleExpr Hash Lid", No("method call")),
            ("SimpleExpr HashOpTok Sp SimpleDot", Yes),
            ("SimpleDot", Yes),
        ],
    ),
    (
        "SimpleDot",
        &[
            ("SimpleDot Dot LP SeqExpr RP", Yes),
            ("SimpleDot Dot LB SeqExpr RB", Yes),
            ("SimpleDot Dot LC SeqExpr RC", No("bigarray index")),
            (
                "SimpleDot (Dot ModLongident)? DotOpTok Sp (LP ExprSemiList RP / LB ExprSemiList RB / LC ExprSemiList RC)",
                No("index operator"),
            ),
            ("SimpleDot Dot LabelLongident", Yes),
            ("SimpleAtom", Yes),
        ],
    ),
    (
        "SimpleAtom",
        &[
            (
                "LP K<'module'> ExtAttrs ModuleExpr (Colon ModuleType)? RP",
                Yes,
            ),
            ("LP SeqExpr TypeConstraint RP", Yes),
            ("LP SeqExpr RP", Yes),
            ("ValLongident", Yes),
            ("K<'begin'> ExtAttrs SeqExpr? K<'end'>", Yes),
            ("K<'new'> ExtAttrs ClassLongident", No("object")),
            ("K<'object'> ExtAttrs ClassStructure K<'end'>", No("object")),
            ("Constant", Yes),
            (
                "ModLongident Dot LP K<'module'> ExtAttrs ModuleExpr Colon ModuleType RP",
                Yes,
            ),
            ("ModLongident Dot LP SeqExpr RP", Yes),
            ("ModLongident Dot LP RP", Yes),
            (
                "ModLongident Dot LBraceLt ObjectExprContent? GtRBrace",
                No("object"),
            ),
            ("ModLongident Dot LC RecordExprContent RC", Yes),
            (
                "ModLongident Dot LBracketBar ExprSemiList? BarRBracket",
                Yes,
            ),
            ("ModLongident Dot LB ExprSemiList RB", Yes),
            ("ModLongident Dot LB RB", Yes),
            ("ConstrLongident", Yes),
            ("Tag", No("polymorphic variant")),
            ("PrefixOpTok Sp SimpleAtom", Yes),
            ("Bang SimpleAtom", Yes),
            ("LBraceLt ObjectExprContent? GtRBrace", No("object")),
            ("Extension", No("extension")),
            ("LC RecordExprContent RC", Yes),
            ("LBracketBar ExprSemiList? BarRBracket", Yes),
            ("LB ExprSemiList RB", Yes),
        ],
    ),
    (
        "LetBindings",
        &[
            (
                "KLet Percent AttrId Attrs K<'rec'>? LetBindingBodyPun PostAttrs AndLetBindingPun*",
                No("extension"),
            ),
            ("LetBindingsNoExt", Yes),
        ],
    ),
    (
        "Pattern",
        &[
            ("Pattern K<'as'> ValIdent ColonColon PatCons", Yes),
            ("Pattern K<'as'> ValIdent", Yes),
            ("Pattern Attribute", Yes),
            ("Pattern Bar PatTuple", Yes),
            ("PatTuple", Yes),
        ],
    ),
    (
        "PatTuple",
        &[
            (
                "PatTupleElem (Comma PatTupleElem)+ (Comma DotDot)?",
                No("partial tuple pattern"),
            ),
            ("PatTupleElem Comma DotDot", No("partial tuple pattern")),
            ("PatCons", Yes),
        ],
    ),
    (
        "PatTupleElem",
        &[
            ("LabelTok Sp SimplePattern", No("labeled tuple pattern")),
            (
                "Tilde LP Lid Colon CoreType RP",
                No("labeled tuple pattern"),
            ),
            ("Tilde Lid", No("labeled tuple pattern")),
            (
                "PatCons (K<'as'> ValIdent)+ (ColonColon PatCons)? &Comma",
                Yes,
            ),
            ("PatCons", Yes),
        ],
    ),
    (
        "PatCons",
        &[("PatGen ColonColon PatCons", Yes), ("PatGen", Yes)],
    ),
    (
        "PatGen",
        &[
            ("ConstrLongident LP K<'type'> Lid+ RP SimplePattern", Yes),
            ("ConstrLongident PatGen", Yes),
            ("Tag PatGen", No("polymorphic variant")),
            ("K<'lazy'> ExtAttrs SimplePattern", No("lazy pattern")),
            ("K<'exception'> ExtAttrs PatGen", No("exception pattern")),
            (
                "K<'effect'> PatGen Comma SimplePattern",
                No("effect pattern"),
            ),
            ("SimplePattern", Yes),
        ],
    ),
    (
        "SimplePattern",
        &[
            ("ValIdent", Yes),
            ("Underscore", Yes),
            ("SignedConstant DotDot SignedConstant", No("range pattern")),
            ("SignedConstant", Yes),
            ("ModLongident Dot SimpleDelimitedPattern", Yes),
            ("ModLongident Dot LB RB", Yes),
            ("ModLongident Dot LP RP", Yes),
            ("ModLongident Dot LP Pattern RP", Yes),
            ("ConstrLongident", Yes),
            ("Tag", No("polymorphic variant")),
            ("Hash TypeLongident", No("polymorphic variant")),
            (
                "LP K<'module'> ExtAttrs ModuleName (Colon ModuleType)? RP",
                Yes,
            ),
            ("LP Pattern Colon CoreType RP", Yes),
            ("LP Pattern RP", Yes),
            ("SimpleDelimitedPattern", Yes),
            ("Extension", No("extension")),
        ],
    ),
    (
        "SimpleDelimitedPattern",
        &[
            ("LC RecordPatContent RC", Yes),
            ("LB Pattern (Semi Pattern)* Semi? RB", Yes),
            (
                "LBracketBar Pattern (Semi Pattern)* Semi? BarRBracket",
                No("array pattern"),
            ),
            ("LBracketBar BarRBracket", No("array pattern")),
        ],
    ),
    (
        "SignedConstant",
        &[
            ("Constant", Yes),
            ("(Minus / Plus) (FloatLit / IntLit) Sp", No("float pattern")),
        ],
    ),
];

/// The alternatives of the rule `name`, one space between two symbols.
fn alternatives(grammar: &str, name: &str) -> Vec<String> {
    let head = format!("\n{name} <-");
    let start = grammar
        .find(&head)
        .unwrap_or_else(|| panic!("no rule {name}"))
        + head.len();
    let rule = &grammar[start..];
    let rule = &rule[..rule.find("\n\n").unwrap_or(rule.len())];
    let (mut depth, mut out) = (0, vec![String::new()]);
    for word in rule.split_whitespace() {
        if word == "/" && depth == 0 {
            out.push(String::new());
            continue;
        }
        depth += word.matches('(').count();
        depth -= word.matches(')').count();
        let last = out.last_mut().expect("an alternative");
        if !last.is_empty() {
            last.push(' ');
        }
        last.push_str(word);
    }
    out
}

#[test]
fn adr0277_i8_every_alternative_is_classified() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let grammar = std::fs::read_to_string(dir.join("grammar/OCaml.hpeg")).expect("grammar");
    let tested: BTreeSet<&str> = FORMS
        .iter()
        .map(|(_, _, form)| form.split(" `").next().unwrap_or(form))
        .collect();
    for (rule, table) in ALTERNATIVES {
        let listed: Vec<&str> = table.iter().map(|(alt, _)| *alt).collect();
        assert_eq!(
            alternatives(&grammar, rule),
            listed,
            "the alternatives of {rule}"
        );
        for (alt, known) in *table {
            if let No(form) = known {
                assert!(
                    tested.contains(form),
                    "{rule}: no program for `{alt}` ({form})"
                );
            }
        }
    }
}

/// The forms left in the embedded standard library, by file.
const LIBRARY_FORMS: &[(&str, &[(&str, usize)])] = &[
    ("arg.ml", &[("exception pattern", 2)]),
    (
        "buffer.ml",
        &[
            ("exception pattern", 1),
            ("labeled argument", 4),
            ("range pattern", 3),
        ],
    ),
    ("bytes.ml", &[("range pattern", 12)]),
    ("camlinternalFormatBasics.ml", &[("polymorphic variant", 2)]),
    (
        "camlinternalLazy.ml",
        &[("labeled argument", 1), ("lazy expression", 1)],
    ),
    ("char.ml", &[("range pattern", 23)]),
    ("digest.ml", &[("range pattern", 3)]),
    ("domain.ml", &[("exception pattern", 1)]),
    ("ephemeron.ml", &[("lazy expression", 1)]),
    ("filename.ml", &[("range pattern", 2)]),
    ("fun.ml", &[("exception pattern", 1)]),
    ("gc.ml", &[("labeled argument", 1)]),
    ("in_channel.ml", &[("exception pattern", 8)]),
    (
        "lazy.ml",
        &[("exception pattern", 1), ("lazy expression", 2)],
    ),
    ("lexing.ml", &[("labeled argument", 1)]),
    ("mutex.ml", &[("exception pattern", 1)]),
    ("printexc.ml", &[("exception pattern", 1)]),
    ("random.ml", &[("labeled argument", 29)]),
    ("stdlib.ml", &[("range pattern", 1)]),
    ("string.ml", &[("labeled argument", 52)]),
    ("uchar.ml", &[("range pattern", 5)]),
];

#[test]
fn adr0277_i8_library_forms_are_listed() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("lib/stdlib");
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .expect("the standard library")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "ml"))
        .collect();
    files.sort();
    let mut got = String::new();
    for path in files {
        let text = std::fs::read_to_string(&path).expect("source");
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        with_compile_stack(|| {
            let cst = parse(&text)?;
            unsupported_forms(&cst, &mut |form, _| *counts.entry(form).or_default() += 1);
            Ok(())
        })
        .expect("parse");
        if !counts.is_empty() {
            let name = path.file_name().expect("name").to_string_lossy();
            got.push_str(&format!("{name}: {counts:?}\n"));
        }
    }
    let want: String = LIBRARY_FORMS
        .iter()
        .map(|(name, counts)| {
            let counts: BTreeMap<_, _> = counts.iter().copied().collect();
            format!("{name}: {counts:?}\n")
        })
        .collect();
    assert_eq!(got, want);
}

#[test]
fn adr0277_i9_atomic_operations() {
    assert_prints(
        "let () =\n\
         \x20 let a = Atomic.make 1 in\n\
         \x20 let p b = print_int (if b then 1 else 0) in\n\
         \x20 p (Atomic.compare_and_set a 1 7); p (Atomic.compare_and_set a 1 7);\n\
         \x20 print_int (Atomic.get a); print_int (Atomic.exchange a 5); print_int (Atomic.get a);\n\
         \x20 print_int (Atomic.fetch_and_add a 3); print_int (Atomic.get a);\n\
         \x20 Atomic.incr a; print_int (Atomic.get a); Atomic.decr a; print_int (Atomic.get a);\n\
         \x20 Atomic.set a 2; print_int (Atomic.get a)\n",
        "1077558982",
    );
}

#[test]
fn adr0277_i10_small_forms() {
    assert_prints(
        "let () =\n\
         \x20 assert (1 = 1);\n\
         \x20 try assert (1 = 2) with Assert_failure (f, l, c) ->\n\
         \x20   print_string f; print_int l; print_int c\n",
        "main.ml36",
    );
    assert_prints(
        "let () =\n\
         \x20 print_char \"abc\".[2]; print_char (String.sub \"xyz\" 1 2).[0];\n\
         \x20 (try print_char \"abc\".[3] with Invalid_argument m -> print_string m);\n\
         \x20 (try print_char \"abc\".[-1] with Invalid_argument _ -> print_string \"!\")\n",
        "cyindex out of bounds!",
    );
    assert_prints(
        "let ( !- ) x = 0 - x\nlet ( #+ ) a b = a * 10 + b\n\
         let () = print_int (!- 3); print_int (1 #+ 3); print_int (1 #+ 2 #+ 3)\n",
        "-313123",
    );
    assert_prints(
        "let () = print_string {|a\"\\n|}; print_string {id|b|}c|id}; print_string {||}\n",
        "a\"\\nb|}c",
    );
    assert_prints(
        "let f = function -1 -> 1 | 2 -> 2 | -3 | +4 -> 3 | _ -> 0\n\
         let () = print_int (f (-1)); print_int (f 1); print_int (f 2); print_int (f (-3)); print_int (f 4)\n",
        "10233",
    );
}

#[test]
fn adr0277_i10_contents_of_a_ref() {
    assert_prints(
        "let () =\n\
         \x20 let r = ref 1 in\n\
         \x20 print_int r.contents; r.contents <- 3; print_int !r;\n\
         \x20 let s = { contents = 4 } in\n\
         \x20 s := !s + 1; print_int s.contents; print_int (match s with { contents = x } -> x)\n",
        "1355",
    );
    // A record type of the file may declare the field too.
    assert_prints(
        "type t = { mutable contents : int; other : int }\n\
         let () =\n\
         \x20 let r = ref 1 and t = { contents = 2; other = 3 } in\n\
         \x20 r.contents <- 4; t.contents <- 5;\n\
         \x20 print_int !r; print_int r.contents; print_int t.contents; print_int t.other\n",
        "4453",
    );
}

#[test]
fn adr0277_a1_library_modules_with_mutable_state() {
    assert_prints(
        "let () =\n\
         \x20 let q = Queue.create () in\n\
         \x20 Queue.add 1 q; Queue.push 2 q; print_int (Queue.length q);\n\
         \x20 print_int (Queue.fold (fun a x -> a * 10 + x) 0 q); print_int (Queue.pop q);\n\
         \x20 Queue.add 3 q; Queue.iter print_int q\n",
        "212123",
    );
    assert_prints(
        "let () =\n\
         \x20 let s = Stack.create () in\n\
         \x20 Stack.push 1 s; Stack.push 3 s; print_int (Stack.pop s); print_int (Stack.length s);\n\
         \x20 print_int (Stack.top s)\n",
        "311",
    );
    assert_prints(
        "let () =\n\
         \x20 let b = Buffer.create 2 in\n\
         \x20 Buffer.add_string b \"hello\"; Buffer.add_char b ' '; Buffer.add_string b \"world\";\n\
         \x20 print_string (Buffer.contents b); print_int (Buffer.length b);\n\
         \x20 Buffer.clear b; Printf.bprintf b \"%d-%s\" 7 \"x\"; print_string (Buffer.contents b)\n",
        "hello world117-x",
    );
}
