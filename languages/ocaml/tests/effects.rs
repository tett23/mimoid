//! Effect handlers without and with optimization. The expected output is that of OCaml 5.5.2.

use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use mimoid_ocaml::lower::FRONTEND;
use std::path::Path;

const HEAD: &str = "open Effect
open Effect.Deep
type _ Effect.t += Ask : int Effect.t | Num : int -> int Effect.t
let feed k x = CONTINUE
";

fn assert_prints(source: &str, expected: &str) {
    let mods = compile_program(&FRONTEND, &[(Path::new("main.ml"), source)]).expect("compile");
    assert_e2e_without_and_with_optimization(&mods, expected);
}

#[test]
fn handlers_run_without_and_with_optimization() {
    let source = include_str!("effects/handlers.ml");
    assert_prints(source, include_str!("effects/handlers.out"));
}

#[test]
fn records_of_handlers_run_as_they_are_written() {
    let source = include_str!("effects/records.ml");
    assert_prints(source, include_str!("effects/records.out"));
}

/// A continuation is not a value (ADR 0012), so each `continue` that cannot be a part of its own
/// clause, or that can run twice, is an error at its place (ADR 0307).
#[test]
fn adr0307_i1_other_uses_of_continuations_are_errors_at_their_places() {
    let ask = "try_with (fun () -> perform Ask + 1) () { effc = EFFC }";
    let effc = "(fun (type a) (e : a Effect.t) -> CASES)";
    let clause = "match e with Ask -> Some (fun (k : (a, _) continuation) -> BODY) | _ -> None";
    let inner = "try_with (fun () -> perform (Num 1)) () { effc = (fun (type b) (f : b Effect.t) -> \
                 match f with Num _ -> Some (fun (j : (b, _) continuation) -> BODY) | _ -> None) }";
    let clauses = [
        ("let go () = ¶continue k 4 in go ()", 1),
        ("(fun () -> ¶continue k 4) ()", 1),
        ("List.fold_left (fun _ x -> ¶continue k x) 0 [4]", 1),
        ("let j = k in ¶continue j 4", 1),
        ("ignore (¶continue k 1); ¶continue k 2", 2),
        ("try ¶continue k 1 with _ -> ¶continue k 2", 2),
        (
            "let r = ref 0 in for i = 1 to 2 do r := ¶continue k i done; !r",
            1,
        ),
        (&inner.replace("BODY", "¶continue k 7"), 1),
        (
            &inner.replace("BODY", "if e == e then continue j 1 else ¶continue k 7"),
            1,
        ),
    ];
    let mut programs: Vec<(String, usize)> = clauses
        .iter()
        .map(|(body, n)| (clause.replace("BODY", body), *n))
        .map(|(cases, n)| (ask.replace("EFFC", &effc.replace("CASES", &cases)), n))
        .collect();
    let whole = [
        // An operation without a case of its own is also printed, or handled.
        format!("print_string \"seen\"; {}", clause.replace("BODY", "0")),
        "match e with Num _ -> None | _ -> Some (fun _ -> 0)".to_owned(),
    ];
    for cases in whole {
        let effc = effc.replace("CASES", &cases).replacen('(', "¶(", 1);
        programs.push((ask.replace("EFFC", &effc), 1));
    }
    programs.push((
        "let h = fun _ -> None in try_with (fun () -> 1) () { effc = ¶h }".to_owned(),
        1,
    ));
    programs.push(("feed (fun x -> x) 1".to_owned(), 1));

    for (program, count) in programs {
        let head = if program.starts_with("feed") {
            HEAD.replace("CONTINUE", "¶continue k x")
        } else {
            HEAD.replace("CONTINUE", "ignore k; x")
        };
        let marked = format!("{head}let () = print_int ({program})\n");
        let (source, places) = places(&marked);
        assert_eq!(places.len(), count, "{marked}");
        let error = compile_program(&FRONTEND, &[(Path::new("main.ml"), &source)])
            .expect_err("a continuation as a value");
        let found: Vec<&str> = error.lines().collect();
        assert_eq!(found.len(), count, "{error}");
        for (line, place) in found.iter().zip(places) {
            let start = format!("main.ml:{place}: unsupported expression `");
            assert!(line.starts_with(&start), "{start}: {error}");
        }
    }
}

/// `marked` without its `¶`, and the places where they were.
fn places(marked: &str) -> (String, Vec<String>) {
    let mut found = Vec::new();
    for (i, line) in marked.lines().enumerate() {
        for (n, (at, _)) in line.match_indices('¶').enumerate() {
            let column = line[..at].chars().count() - n + 1;
            found.push(format!("{}:{column}", i + 1));
        }
    }
    (marked.replace('¶', ""), found)
}
