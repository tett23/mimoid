use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_ocaml::lower::FRONTEND;

fn compile(body: &str) -> Result<Vec<mimoid::frontend_ir::FrontendCoreModule>, String> {
    compile_program(
        &FRONTEND,
        &[
            SourceText::utf8(
                "input.ml",
                "let apply v ~f = f v ~off:1 ~len:2\nlet reversed v ~f = f v ~len:2 ~off:1",
            ),
            SourceText::utf8(
                "input.mli",
                "val apply : int -> f:(int -> off:int -> len:int -> int) -> int\nval reversed : int -> f:(int -> len:int -> off:int -> int) -> int",
            ),
            SourceText::utf8("main.ml", body),
        ],
    )
}

const RESULT: &str = r#"let () =
  print_endline (string_of_int (forward ~f:(fun value ~off ~len ->
    print_endline "called"; value + off + len) 3))
"#;

#[test]
fn adr0391_i1_i3_a1_checks_earlier_callback_destination() {
    let body = format!(
        "let earlier ~f n = Input.apply n ~f
         let rec forward n ~f =
           if n = 0 then Input.apply 39 ~f
           else if n = 1 then earlier ~f 39
           else forward ~f (n - 1)
{RESULT}"
    );
    assert_e2e_wasm_and_native(&compile(&body).unwrap(), "called\n42\n");
    let local = r#"
let () =
  let earlier ~f n = Input.apply n ~f in
  let rec forward n ~f =
    if n = 0 then Input.apply 39 ~f
    else if n = 1 then earlier ~f 39
    else forward ~f (n - 1)
  in print_endline (string_of_int (forward 3 ~f:(fun value ~off ~len ->
    print_endline "called"; value + off + len)))
"#;
    assert_e2e_wasm_and_native(&compile(local).unwrap(), "called\n42\n");
}

#[test]
fn adr0391_i2_a1_retains_unknown_and_conflicting_shapes() {
    for (earlier, rhs) in [
        ("f n ~off:1 ~len:2", "earlier ~f n"),
        (
            "Input.reversed n ~f",
            "if n = 0 then Input.apply 39 ~f else earlier ~f 39",
        ),
        (
            "Input.apply n ~f",
            "if n = 0 then Input.apply 39 ~f else let earlier ~f n = n in earlier ~f 39",
        ),
    ] {
        let body = format!("let earlier ~f n = {earlier}\nlet forward n ~f = {rhs}\n{RESULT}");
        let error = compile(&body).unwrap_err();
        assert!(error.contains("are lost here"), "{error}");
    }
}
