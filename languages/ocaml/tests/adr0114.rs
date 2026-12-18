//! ADR 0114: OCaml stdlib 100% compilation and pre-parsed stdlib cache.

use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_ocaml::lower::FRONTEND;

fn compile_ocaml_sources(
    sources: &[(&str, &str)],
) -> Result<Vec<mimoid::frontend_ir::FrontendCoreModule>, String> {
    let owned: Vec<(String, String)> = sources
        .iter()
        .map(|(p, s)| ((*p).to_owned(), (*s).to_owned()))
        .collect();
    std::thread::Builder::new()
        .stack_size(128 * 1024 * 1024)
        .spawn(move || {
            let inputs: Vec<SourceText> = owned
                .into_iter()
                .map(|(p, s)| SourceText::utf8(p, s))
                .collect();
            compile_program(&FRONTEND, &inputs)
        })
        .expect("spawn compile")
        .join()
        .expect("join compile")
}

#[test]
fn adr0114_i1_external_shadowed_by_let_compiles_and_calls_prev() {
    let mods = compile_ocaml_sources(&[(
        "main.ml",
        r#"external f : int -> int = "%succint"
let f x = f x + 1
let () = print_int (f 1)
"#,
    )])
    .expect("compile external shadowed by let");
    assert_e2e_wasm_and_native(&mods, "3");
}

#[test]
fn adr0114_i2_bool_ctor_patterns_match_true_and_false() {
    let mods = compile_ocaml_sources(&[(
        "main.ml",
        r#"let to_int = function false -> 0 | true -> 1
let m b = match b with true -> 20 | false -> 10
let () =
  print_int (to_int false);
  print_int (to_int true);
  print_int (m false);
  print_int (m true)
"#,
    )])
    .expect("compile bool ctor patterns");
    assert_e2e_wasm_and_native(&mods, "011020");
}

#[test]
fn adr0114_i3_open_printf_resolves_bprintf_sprintf_fprintf() {
    let mods = compile_ocaml_sources(&[(
        "main.ml",
        r#"open Printf

let () =
  let b = Buffer.create 16 in
  bprintf b "hi:%d" 7;
  let s = sprintf "[%s]" "hi:7" in
  fprintf stdout "%s" s;
  let open Format in
  printf "|%s" (sprintf "%d" 9)
"#,
    )])
    .expect("compile open Printf");
    assert_e2e_wasm_and_native(&mods, "[hi:7]|9");
}

#[test]
fn adr0114_i4_first_class_module_and_extension_constructor() {
    let mods = compile_ocaml_sources(&[(
        "main.ml",
        r#"type _ id = ..
type (_, _) eq = Equal : ('a, 'a) eq
module type S = sig type t type _ id += Id : t id end
type 'a t = (module S with type t = 'a)

let make (type a) () : a t =
  (module struct type t = a type _ id += Id : t id end)

let uid (type a) ((module A) : a t) =
  let _ec = [%extension_constructor A.Id] in
  1

let provably_equal (type a b) ((module A) : a t) ((module B) : b t) : (a, b) eq option =
  match A.Id with
  | B.Id -> Some Equal
  | _ -> None

let () =
  let a = make () in
  let b = make () in
  let r1 = match provably_equal a a with Some Equal -> 1 | None -> 0 in
  let r2 = match provably_equal a b with Some Equal -> 1 | None -> 0 in
  print_int (uid a);
  print_int r1;
  print_int r2
"#,
    )])
    .expect("compile first-class module and extension_constructor");
    assert_e2e_wasm_and_native(&mods, "110");
}
