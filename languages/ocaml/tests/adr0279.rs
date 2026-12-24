//! ADR 0279: the standard error, `exit`, `at_exit` and uncaught exceptions.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::{output_wasip1_start, outputs_wasm_and_native};
use mimoid_ocaml::files::export_functions;
use mimoid_ocaml::lower::FRONTEND;

fn sources(files: &[(&str, &str)]) -> Vec<SourceText> {
    files
        .iter()
        .map(|(path, text)| SourceText::utf8(path, *text))
        .collect()
}

fn compile(files: &[(&str, &str)]) -> Vec<FrontendCoreModule> {
    compile_program(&FRONTEND, &sources(files)).expect("compile OCaml")
}

/// `files` ends with `code` after writing `stdout` and `stderr`, on every target.
fn assert_files_end(files: &[(&str, &str)], stdout: &str, stderr: &str, code: i32) {
    let mods = compile(files);
    let [wasm, native] = outputs_wasm_and_native(&mods);
    for run in [wasm, native, output_wasip1_start(&mods)] {
        let got = (
            String::from_utf8_lossy(&run.stdout).into_owned(),
            String::from_utf8_lossy(&run.stderr).into_owned(),
            run.status.code(),
        );
        assert_eq!(
            got,
            (stdout.to_owned(), stderr.to_owned(), Some(code)),
            "{files:?}"
        );
    }
}

/// The program writes `a` first.
fn assert_ends(body: &str, stdout: &str, stderr: &str, code: i32) {
    let source = format!("let () = print_string \"a\"\n{body}\n");
    assert_files_end(&[("main.ml", &source)], stdout, stderr, code);
}

fn fatal(exception: &str) -> String {
    format!("Fatal error: exception {exception}\n")
}

#[test]
fn adr0279_i1_error_output_goes_to_stderr() {
    assert_ends(
        "let () = prerr_string \"E\"; prerr_int 4; output_char stderr 'F'",
        "a",
        "E4F",
        0,
    );
    assert_ends(
        "let () = Printf.eprintf \"E%d\" 3; Format.eprintf \"F%s\" \"x\"; Printf.fprintf stderr \"G\";\n\
         \x20 Printf.fprintf stdout \"b\"; prerr_endline \"!\"",
        "ab",
        "E3FxG!\n",
        0,
    );
    assert_ends(
        "let () = Format.fprintf Format.err_formatter \"H%d\" 1;\n\
         \x20 Format.pp_print_int Format.err_formatter 2; Format.pp_print_int Format.std_formatter 3",
        "a3",
        "H12",
        0,
    );
    // The channel is a value.
    assert_ends(
        "let put c = output_string c \"x\"\nlet () = put stderr; put stdout; put stderr",
        "ax",
        "xx",
        0,
    );
}

#[test]
fn adr0279_i2_libraries_without_stderr_do_not_import_it() {
    let effects = |text: &str| {
        let sources = sources(&[("lib.ml", text)]);
        let mut mods = compile_program(&FRONTEND, &sources).expect("compile OCaml");
        export_functions(&sources, &mut mods, &["Lib__f".to_owned()]).expect("export");
        assert!(
            mods.iter()
                .flat_map(|m| &m.funcs)
                .all(|f| f.name != "mimoid_entry")
        );
        let mut ops: Vec<String> = mods
            .iter()
            .flat_map(|m| &m.host_effects)
            .map(|e| e.op.clone())
            .collect();
        ops.sort();
        ops.dedup();
        ops
    };
    assert_eq!(effects("let f x = print_int x\n"), ["rt_putstr"]);
    assert_eq!(
        effects("let f x = print_char x; print_endline \"\"\n"),
        ["rt_putstr"]
    );
    assert_eq!(
        effects("let f x = prerr_int x\n"),
        ["rt_hput_bytes", "rt_putstr"]
    );
}

#[test]
fn adr0279_i3_exit_sets_the_code() {
    assert_ends("let () = exit 3; print_string \"b\"", "a", "", 3);
    assert_ends("let () = exit 0", "a", "", 0);
    assert_ends("let () = exit 256", "a", "", 0);
    assert_ends("let () = exit (-1)", "a", "", 255);
}

#[test]
fn adr0279_i4_handlers_do_not_see_exit() {
    for body in [
        "let () = try exit 3 with _ -> print_string \"c\"",
        "let () = try exit 3 with e -> print_string \"c\"; raise e",
        "let () = match exit 3 with () -> () | exception _ -> print_string \"c\"",
        "let () = Fun.protect ~finally:(fun () -> print_string \"c\") (fun () -> exit 3)",
    ] {
        assert_ends(body, "a", "", 3);
    }
}

#[test]
fn adr0279_i5_uncaught_exceptions_exit_2() {
    for (body, exception) in [
        ("let () = failwith \"boom\"", "Failure(\"boom\")"),
        ("let () = raise Not_found", "Not_found"),
        ("let () = invalid_arg \"i\"", "Invalid_argument(\"i\")"),
        ("exception E\nlet () = raise E", "Main.E"),
        (
            "exception E of int * string * float\nlet () = raise (E (1, \"b\", 1.5))",
            "Main.E(1, \"b\", _)",
        ),
        (
            "exception E of char * bool\nlet () = raise (E ('a', true))",
            "Main.E(97, 1)",
        ),
        (
            "module M = struct exception E of int end\nlet () = raise (M.E 4)",
            "Main.M.E(4)",
        ),
        // A handler that does not match throws the same exception again.
        (
            "let () = try failwith \"x\" with Not_found -> ()",
            "Failure(\"x\")",
        ),
        // The exceptions of functions have no name here (ADR 0279, 3).
        (
            "let f () = let exception L of int in raise (L 3)\nlet () = f ()",
            "_",
        ),
    ] {
        assert_ends(body, "a", &fatal(exception), 2);
    }
    assert_files_end(
        &[
            ("main.ml", "let () = Other.f 5\n"),
            ("other.ml", "exception E of int\nlet f x = raise (E x)\n"),
        ],
        "",
        &fatal("Other.E(5)"),
        2,
    );
}

#[test]
fn adr0279_i6_normal_end_exits_0() {
    assert_ends("let () = print_string \"b\"", "ab", "", 0);
}

#[test]
fn adr0279_i7_at_exit_runs_in_reverse_order() {
    let with = |last: &str| {
        format!(
            "let () = at_exit (fun () -> print_string \"x\"); at_exit (fun () -> print_string \"y\")\n{last}"
        )
    };
    assert_ends(&with("let () = exit 3"), "ayx", "", 3);
    assert_ends(&with(""), "ayx", "", 0);
    assert_ends(
        &with("let () = failwith \"boom\""),
        "ayx",
        &fatal("Failure(\"boom\")"),
        2,
    );
    // The other functions run after one that raises or ends the program.
    assert_ends(
        &with("let () = at_exit (fun () -> failwith \"late\")"),
        "ayx",
        &fatal("Failure(\"late\")"),
        2,
    );
    assert_ends(&with("let () = at_exit (fun () -> exit 5)"), "ayx", "", 5);
}

#[test]
fn adr0279_a2_assert_failure_text() {
    // ocaml/ocaml `testsuite/tests/parsing/assert_location.ml`.
    assert_files_end(
        &[(
            "assert_location.ml",
            "\n\n\n\nlet () = (\n    assert false\n  )\n",
        )],
        "",
        &fatal("Assert_failure(\"assert_location.ml\", 6, 4)"),
        2,
    );
}
