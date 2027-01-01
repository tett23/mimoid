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
    print_endline "called"; value + off * 2 + len) 38))
"#;

#[test]
fn adr0393_i1_i3_a1_inherits_explicit_callback_evidence() {
    let body = format!(
        "let first ~f n = Input.apply n ~f
         let second n ~f = first ~f n
         let forward ~f n = second n ~f
         {RESULT}"
    );
    assert_e2e_wasm_and_native(&compile(&body).unwrap(), "called\n42\n");

    let local = r#"
let () =
  let first ~f n = Input.apply n ~f in
  let second n ~f = first ~f n in
  let forward ~f n = second n ~f in
  print_endline (string_of_int (forward ~f:(fun value ~off ~len ->
    print_endline "called"; value + off * 2 + len) 38))
"#;
    assert_e2e_wasm_and_native(&compile(local).unwrap(), "called\n42\n");
}

#[test]
fn adr0393_i2_a1_requires_explicit_callback_evidence() {
    let cases = [
        "let earlier ~f n = f n ~off:1 ~len:2
         let forward ~f n = earlier ~f n",
        "let first n ~f = Input.apply n ~f
         let reverse n ~f = Input.reversed n ~f
         let forward ~f n = if n = 0 then first n ~f else reverse n ~f",
        "let earlier ~f n = Input.apply n ~f
         let forward ~f n = let earlier ~f n = n in earlier ~f n",
        "let earlier ~f ~g n =
           if n = 0 then Input.apply n ~f else g n ~off:1 ~len:2
         let forward ~f n = earlier ~g:f ~f:(fun n ~off ~len -> n + off + len) n",
    ];
    for bindings in cases {
        let error = compile(&format!("{bindings}\n{RESULT}")).unwrap_err();
        assert!(error.contains("are lost here"), "{error}");
    }
}
