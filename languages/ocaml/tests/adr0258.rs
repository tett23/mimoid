//! ADR 0258: negative and huge lengths of the arrays and the byte sequences of OCaml.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::{assert_e2e_in_limited_memory, assert_e2e_runs_out_of_memory};
use mimoid_ocaml::lower::FRONTEND;

fn compile(source: String) -> Vec<FrontendCoreModule> {
    std::thread::Builder::new()
        .stack_size(128 * 1024 * 1024)
        .spawn(move || {
            compile_program(&FRONTEND, &[SourceText::utf8("main.ml", source)])
                .expect("compile OCaml")
        })
        .expect("spawn compile")
        .join()
        .expect("join compile")
}

#[test]
fn adr0258_i5_negative_and_huge_lengths() {
    let caught = r#"
let show f =
  print_endline (try string_of_int (f ()) with Invalid_argument s -> "Invalid_argument " ^ s)
let array n = show (fun () -> Array.length (Array.make n 0))
let bytes n = show (fun () -> Bytes.length (Bytes.create n))
let floats n = show (fun () -> Array.length (Array.create_float n))
let () =
  array 0; array 2; array (-1); array (1 lsl 54); array min_int;
  bytes 0; bytes 2; bytes (-1); bytes ((1 lsl 57) - 8);
  show (fun () -> Bytes.length (Bytes.make (-1) 'x'));
  floats 2; floats (-1); floats (1 lsl 54);
  show (fun () -> Float.Array.length (Float.Array.create (-1)));
  show (fun () -> Float.Array.length (Float.Array.make (-1) 0.));
  show (fun () -> Array.length (Array.init (-1) (fun i -> i)));
  show (fun () -> Bigarray.Array1.dim (Bigarray.Array1.create Bigarray.int Bigarray.c_layout (-1)));
  show (fun () ->
    Bigarray.Array2.dim2 (Bigarray.Array2.create Bigarray.int Bigarray.c_layout 0 3));
  print_endline (string_of_bool
    (Sys.max_array_length = (1 lsl 54) - 1 && Sys.max_string_length = (1 lsl 57) - 9))
"#;
    assert_e2e_in_limited_memory(
        &compile(caught.to_owned()),
        "0\n2\nInvalid_argument Array.make\nInvalid_argument Array.make\n\
         Invalid_argument Array.make\n\
         0\n2\nInvalid_argument Bytes.create\nInvalid_argument Bytes.create\n\
         Invalid_argument Bytes.create\n\
         2\nInvalid_argument Float.Array.create\nInvalid_argument Float.Array.create\n\
         Invalid_argument Float.Array.create\nInvalid_argument Array.make\n\
         Invalid_argument Array.init\n\
         Invalid_argument Bigarray.create\n3\ntrue\n",
    );
    for huge in [
        "Array.length (Array.make ((1 lsl 54) - 1) 0)",
        "Bytes.length (Bytes.create ((1 lsl 57) - 9))",
        "Bigarray.Array2.dim1 (Bigarray.Array2.create Bigarray.int Bigarray.c_layout \
         (1 lsl 32) (1 lsl 32))",
    ] {
        let source = format!(
            "let () = print_endline \"start\";\n  \
             print_int (try {huge} with Invalid_argument _ -> -1)\n"
        );
        assert_e2e_runs_out_of_memory(&compile(source), "start\n");
    }
}
