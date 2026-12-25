//! ADR 0089: OCaml `Format` module, `ppx_optcomp` duplicate module boundary, and C-stub boundary.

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

fn run_ocaml_sources(sources: &[(&str, &str)], expected: &str) {
    let mods = compile_ocaml_sources(sources).expect("compile_program");
    assert_e2e_wasm_and_native(&mods, expected);
}

fn assert_ocaml_error(sources: &[(&str, &str)], want: &str) {
    let err = compile_ocaml_sources(sources).expect_err("must be rejected");
    assert!(err.contains(want), "want `{want}`, got: {err}");
}

#[test]
fn adr0089_i1_format_ksprintf_and_str_formatter() {
    run_ocaml_sources(
        &[(
            "main.ml",
            r#"let () =
  let a = Format.ksprintf (fun s -> s) "v=%d" 42 in
  let b = Format.kasprintf (fun s -> s ^ "!") "n=%s" "hi" in
  let c = Format.asprintf "a=%d,b=%b" 7 true in
  let d = Format.sprintf "c=%c" 'Z' in
  Format.pp_print_string Format.str_formatter "ok";
  let e = Format.flush_str_formatter () in
  Format.fprintf Format.str_formatter "%s:%d" "k" 3;
  let f = Format.flush_str_formatter () in
  print_string (a ^ "|" ^ b ^ "|" ^ c ^ "|" ^ d ^ "|" ^ e ^ "|" ^ f)
"#,
        )],
        "v=42|n=hi!|a=7,b=true|c=Z|ok|k:3",
    );
}

#[test]
fn adr0089_i1_format_pp_functions_and_multi_file() {
    run_ocaml_sources(
        &[
            (
                "main.ml",
                r#"let () =
  Writer.emit_scalars ();
  let s = Format.flush_str_formatter () in
  Format.printf "%s|" s
"#,
            ),
            (
                "writer.ml",
                r#"let emit_scalars () =
  let ppf = Format.str_formatter in
  Format.pp_print_string ppf "s:";
  Format.pp_print_int ppf 10;
  Format.pp_print_space ppf ();
  Format.pp_print_float ppf 3.0;
  Format.pp_print_char ppf ',';
  Format.pp_print_bool ppf false;
  Format.pp_print_newline ppf ()
"#,
            ),
        ],
        "s:10 3.,false\n|",
    );

    run_ocaml_sources(
        &[(
            "main.ml",
            r#"let () =
  Format.fprintf Format.std_formatter "std|";
  Format.fprintf Format.err_formatter "err|";
  Format.eprintf "ep"
"#,
        )],
        // `err_formatter` and `eprintf` write to the standard error (ADR 0279).
        "std|",
    );

    run_ocaml_sources(
        &[(
            "main.ml",
            r#"let () =
  let ppf = Format.str_formatter in
  Format.pp_print_list Format.pp_print_string ppf ["x"; "y"];
  Format.pp_force_newline ppf ();
  Format.pp_print_list ~pp_sep:(fun f () -> Format.pp_print_string f "-") Format.pp_print_int ppf [1; 2; 3];
  print_string (Format.flush_str_formatter ())
"#,
        )],
        "xy\n1-2-3",
    );
}

#[test]
fn adr0089_i1_format_dynamic_or_unsupported_fails() {
    assert_ocaml_error(
        &[(
            "main.ml",
            "let f fmt = Format.sprintf fmt 1\nlet () = print_string (f \"%d\")\n",
        )],
        "unsupported",
    );
    assert_ocaml_error(
        &[(
            "main.ml",
            "let _ = Format.make_formatter (fun _ _ _ -> ()) (fun () -> ())\n",
        )],
        "unresolved name",
    );
}

#[test]
fn adr0089_i2_optcomp_duplicate_module_impl_and_include() {
    run_ocaml_sources(
        &[(
            "main.ml",
            r#"module Impl = struct
  let x = 1
end [@@if ocaml_version < (5, 0, 0)]

module Impl = struct
  let x = 2
end [@@if ocaml_version >= (5, 0, 0)]

include Impl

let () = print_int x
"#,
        )],
        "2",
    );

    run_ocaml_sources(
        &[
            ("main.ml", "let () = print_int Lwt_dls.self_token\n"),
            (
                "lwt_dls.ml",
                r#"module Impl = struct
  let self_token = 10
end [@@if ocaml_version < (5, 0, 0)]

module Impl = struct
  let self_token = 20
end [@@if ocaml_version >= (5, 0, 0) && not (ocaml_version = (5, 0, 0))]

include Impl
"#,
            ),
        ],
        "20",
    );
}

#[test]
fn adr0089_i3_optcomp_unknown_condition_errors() {
    assert_ocaml_error(
        &[(
            "main.ml",
            "let x = 1 [@@if unknown_flag]\nlet () = print_int x\n",
        )],
        "unsupported",
    );
}

#[test]
fn adr0089_i4_c_stub_primitive_decl_lowers_to_lazy_stub() {
    let mods = compile_ocaml_sources(&[(
        "main.ml",
        "external c_fn : int -> int = \"my_c_stub\"\nlet () = print_int (c_fn 1)\n",
    )])
    .expect("ADR 0107: C stub compiles to lazy-error stub");
    mimoid_lang_common::harness::assert_e2e_wasm_and_native_traps(
        &mods,
        "unsupported external `my_c_stub`",
    );
    let mods = compile_ocaml_sources(&[(
        "main.ml",
        "module M = struct\n  external c_fn : int -> int = \"my_c_stub\"\nend\nlet () = print_int (M.c_fn 1)\n",
    )])
    .expect("ADR 0107: module C stub compiles to lazy-error stub");
    mimoid_lang_common::harness::assert_e2e_wasm_and_native_traps(
        &mods,
        "unsupported external `my_c_stub`",
    );
    run_ocaml_sources(
        &[(
            "main.ml",
            r#"external c_fn : int -> int = "my_c_stub" [@@if ocaml_version < (5, 0, 0)]
let () = print_int 42
"#,
        )],
        "42",
    );
}
