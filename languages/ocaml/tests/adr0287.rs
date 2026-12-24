//! ADR 0287: record types of other files and of inner modules.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::{assert_e2e_without_and_with_optimization, assert_wasip1};
use mimoid_ocaml::lower::FRONTEND;
use std::fmt::Write;

const GEO: &str = "type t = { a : int; c : int }\nlet mk x = { a = x; c = x + 1 }\n";

fn try_compile(files: &[(&str, &str)]) -> Result<Vec<FrontendCoreModule>, String> {
    let sources: Vec<SourceText> = files
        .iter()
        .map(|(p, s)| SourceText::utf8(*p, *s))
        .collect();
    compile_program(&FRONTEND, &sources)
}

fn assert_prints(files: &[(&str, &str)], expected: &str) {
    let mods = try_compile(files).expect("compile OCaml");
    assert_e2e_without_and_with_optimization(&mods, expected);
    assert_wasip1(&mods, expected);
}

fn error_of(files: &[(&str, &str)]) -> String {
    match try_compile(files) {
        Ok(_) => panic!("no error for {files:?}"),
        Err(e) => e,
    }
}

#[test]
fn adr0287_i1_records_of_another_file() {
    let main = "let f (v : Geo.t) = v.c\n\
        let () =\n\
        \x20 print_int (Geo.mk 3).Geo.c;\n\
        \x20 print_int (let open Geo in (mk 3).c);\n\
        \x20 print_int Geo.((mk 3).c);\n\
        \x20 print_int (f (Geo.mk 3));\n\
        \x20 print_int { Geo.a = 1; c = 2 }.Geo.c;\n\
        \x20 print_int { (Geo.mk 3) with Geo.a = 9 }.Geo.a;\n\
        \x20 print_int { (Geo.mk 3) with Geo.a = 9 }.c;\n\
        \x20 print_int (match Geo.mk 3 with { Geo.c; _ } -> c);\n\
        \x20 print_int (match Geo.mk 3 with { c = 1; _ } -> 0 | { a = 3; c } -> c | _ -> 1)\n\
        open Geo\n\
        let () = print_int (mk 3).c; print_int { a = 1; c = 2 }.c\n";
    assert_prints(&[("main.ml", main), ("geo.ml", GEO)], "44442944442");
}

#[test]
fn adr0287_i1_assignment_to_a_field_of_another_file() {
    let main = "let v = Cell.make 1\n\
        let () =\n\
        \x20 v.Cell.n <- 5; print_int v.Cell.n;\n\
        \x20 v.n <- v.n + 1; print_int (Cell.get v);\n\
        \x20 let w = { v with Cell.k = 2 } in\n\
        \x20 v.n <- 7; print_int w.n; print_int w.k; print_int v.n;\n\
        \x20 (match v with { Cell.n; _ } -> v.n <- 8; print_int n)\n";
    let cell = "type t = { k : int; mutable n : int }\n\
        let make n = { k = 0; n }\nlet get c = c.n\n";
    assert_prints(&[("main.ml", main), ("cell.ml", cell)], "566277");
}

#[test]
fn adr0287_i1_records_of_inner_modules() {
    let main = "module M = struct type t = { q : int } let mk q = { q } end\n\
        module N = struct module K = struct type t = { p : int; q : int } end end\n\
        let () =\n\
        \x20 print_int { M.q = 4 }.M.q; print_int (M.mk 5).M.q; print_int (M.mk 6).q;\n\
        \x20 print_int { N.K.p = 7; q = 8 }.N.K.q; print_int { N.K.p = 7; q = 8 }.p;\n\
        \x20 print_int (let open M in { q = 9 }.q)\n";
    assert_prints(&[("main.ml", main)], "456879");
}

#[test]
fn adr0287_i1_types_declared_again_and_inline_records() {
    let main = "type t = Geo.t = { a : int; c : int }\n\
        type s = A of { a : int; c : int } | B of { c : int }\n\
        let g = function A { a; c } -> a + c | B { c } -> c\n\
        let () =\n\
        \x20 print_int (Geo.get { a = 1; c = 2 }); print_int (Geo.mk 3).c;\n\
        \x20 print_int (g (A { a = 1; c = 4 })); print_int (g (B { c = 6 }));\n\
        \x20 print_int (match Geo.W { c = 7 } with Geo.W { c } -> c)\n";
    let geo = format!("{GEO}let get v = v.c\ntype w = W of {{ c : int }}\n");
    assert_prints(&[("main.ml", main), ("geo.ml", &geo)], "24567");
}

#[test]
fn adr0287_i1_an_mli_that_shows_the_fields() {
    let main = "let () = print_int (Geo.mk 3).Geo.c; print_int { Geo.a = 5; c = 6 }.a\n";
    let geo = format!("type s = {{ z : int }}\n{GEO}");
    let mli = "type t = { a : int; c : int }\nval mk : int -> t\n";
    assert_prints(
        &[("main.ml", main), ("geo.mli", mli), ("geo.ml", &geo)],
        "45",
    );
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 >> 33).unwrap() % n
    }
}

#[test]
fn adr0287_i2_every_type_reads_its_own_fields() {
    let mut rng = Rng(0x0287_2026_1224);
    for _ in 0..4 {
        let mut files = [String::new(), String::new(), String::new()];
        let mut reads = String::from("let () =\n");
        let mut expected = String::new();
        for t in 0..3 + rng.below(3) {
            // Some of the names a..e, in a random order.
            let mut names = vec!["a", "b", "c", "d", "e"];
            let fields: Vec<&str> = (0..2 + rng.below(4))
                .map(|_| names.remove(rng.below(names.len())))
                .collect();
            let decl: Vec<String> = fields.iter().map(|f| format!("{f} : int")).collect();
            let values: Vec<usize> = fields.iter().map(|_| rng.below(10)).collect();
            let init: Vec<String> = fields
                .iter()
                .zip(&values)
                .map(|(f, v)| format!("{f} = {v}"))
                .collect();
            let file = rng.below(3);
            let source = &mut files[file];
            writeln!(source, "type t{t} = {{ {} }}", decl.join("; ")).unwrap();
            writeln!(source, "let v{t} = {{ {} }}", init.join("; ")).unwrap();
            let module = ["", "A.", "B."][file];
            for (f, v) in fields.iter().zip(&values) {
                writeln!(reads, "  print_int {module}v{t}.{f};").unwrap();
                writeln!(
                    reads,
                    "  print_int (match {module}v{t} with {{ {f} = x; _ }} -> x);"
                )
                .unwrap();
                write!(expected, "{v}{v}").unwrap();
            }
        }
        let main = format!("{}{reads}  ()\n", files[0]);
        assert_prints(
            &[("main.ml", &main), ("a.ml", &files[1]), ("b.ml", &files[2])],
            &expected,
        );
    }
}

#[test]
fn adr0287_i3_the_latest_visible_type_is_made() {
    let t = |n: usize| {
        format!(
            "type t = {{ x : int; y : int }}\nlet tell v = print_int (v.x + {n})\nlet is = function {{ x = 1; y = 2 }} -> true | _ -> false\n"
        )
    };
    let (a, b) = (t(10), t(20));
    let made = |head: &str, module: &str, expected: &str| {
        let main = format!("{head}\nlet v = {{ x = 1; y = 2 }}\nlet () = {module}tell v\n");
        assert_prints(&[("main.ml", &main), ("a.ml", &a), ("b.ml", &b)], expected);
        let mods = try_compile(&[("main.ml", &main), ("a.ml", &a), ("b.ml", &b)]).unwrap();
        format!("{:?}", mods[0].funcs)
    };
    let own = "type t = { x : int; y : int }";
    assert!(made("open A\nopen B", "B.", "21").contains("B___Rec_t"));
    assert!(made("open B\nopen A", "A.", "11").contains("A___Rec_t"));
    assert!(made(&format!("{own}\nopen A"), "A.", "11").contains("A___Rec_t"));
    let last = made(&format!("open A\n{own}\nlet tell _ = print_int 3"), "", "3");
    assert!(last.contains("Main___Rec_t") && !last.contains("A___Rec_t"));
}

#[test]
fn adr0287_i4_no_such_record_type() {
    let main = "open Geo\nlet () =\n  print_int { a = 1; d = 2 }.a\n";
    assert_eq!(
        error_of(&[("main.ml", main), ("geo.ml", GEO)]),
        "main.ml:3:13: no record type has exactly the fields `a`, `d`"
    );
    // Without `open`, the type is not visible.
    let main = "let v = { a = 1; c = 2 }\n";
    assert_eq!(
        error_of(&[("main.ml", main), ("geo.ml", GEO)]),
        "main.ml:1:9: no record type has exactly the fields `a`, `c`"
    );
}

#[test]
fn adr0287_i4_an_mli_hides_the_fields() {
    let mli = "type t\nval mk : int -> t\n";
    for (main, error) in [
        (
            "let () = print_int (Geo.mk 3).Geo.c\n",
            "main.ml:1:20: unsupported field access `(Geo.mk 3).Geo.c`",
        ),
        (
            "let v = { Geo.a = 1; c = 2 }\n",
            "main.ml:1:9: no record type has exactly the fields `a`, `c`",
        ),
    ] {
        let files = [("main.ml", main), ("geo.ml", GEO), ("geo.mli", mli)];
        assert_eq!(error_of(&files), error);
    }
    // The file itself reads them.
    let geo = format!("{GEO}let get v = v.c\n");
    assert_prints(
        &[
            ("main.ml", "let () = print_int (Geo.get (Geo.mk 3))\n"),
            ("geo.ml", &geo),
            ("geo.mli", mli),
        ],
        "4",
    );
}

#[test]
fn adr0287_i5_unknown_fields_are_errors() {
    for (main, error) in [
        (
            "let f v = v.Geo.zz\n",
            "main.ml:1:11: unsupported field access `v.Geo.zz`",
        ),
        (
            "let f v = v.Geo.c <- 1\n",
            "main.ml:1:11: unsupported assignment `v.Geo.c <- 1`",
        ),
        (
            "let f v = { v with Geo.zz = 1 }\n",
            "main.ml:1:11: unsupported record `{ v with Geo.zz = 1 }`",
        ),
        (
            "let f v = match v with { Geo.zz } -> zz\n",
            "main.ml:1:24: unsupported record pattern `{ Geo.zz }`",
        ),
    ] {
        assert_eq!(error_of(&[("main.ml", main), ("geo.ml", GEO)]), error);
    }
}
