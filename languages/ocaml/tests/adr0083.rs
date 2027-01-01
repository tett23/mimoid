//! ADR 0083: OCaml multi-hop module re-exports, functors, and C-stub boundaries.

use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_ocaml::lower::FRONTEND;

fn run_ocaml_sources(sources: &[(&str, &str)], expected: &str) {
    let owned: Vec<(String, String)> = sources
        .iter()
        .map(|(p, s)| ((*p).to_owned(), (*s).to_owned()))
        .collect();
    let mods = std::thread::Builder::new()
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
        .expect("compile_program");
    assert_e2e_wasm_and_native(&mods, expected);
}

#[test]
fn adr0083_i1_multihop_module_aliases_nested_and_include_sig() {
    run_ocaml_sources(
        &[(
            "main.ml",
            r#"module Orig = struct
  let v = 7
  module Inner = struct
    let w = 11
  end
end
module M1 = Orig
module M2 = M1
module Wrap = struct
  module Alias = M2
end
module Inc = struct
  include (M2 : sig val v : int end)
end
let () =
  Printf.printf "%d,%d,%d,%d\n" M2.v Wrap.Alias.Inner.w Inc.v Inc.Inner.w"#,
        )],
        "7,11,7,11\n",
    );
}

#[test]
fn adr0083_i2_functor_same_file_and_multi_arg_and_include_and_anon() {
    run_ocaml_sources(
        &[(
            "main.ml",
            r#"module Make (X : sig val base : int end) = struct
  let add y = X.base + y
end
module Pair (A : sig val x : int end) (B : sig val y : int end) = struct
  let sum = A.x + B.y
end
module Ten = struct
  let base = 10
  let x = 10
end
module Twenty = struct
  let y = 20
end
module A = Make(Ten)
module B = Make(struct let base = 100 end)
module P = Pair(Ten)(Twenty)
module Inc = struct
  include Make(Ten)
end
let () =
  Printf.printf "%d,%d,%d,%d\n" (A.add 5) (B.add 5) P.sum (Inc.add 2)"#,
        )],
        "15,105,30,12\n",
    );
}

#[test]
fn adr0083_i3_cross_file_functor_and_map_make_int() {
    run_ocaml_sources(
        &[
            (
                "main.ml",
                r#"module IntMap = Map.Make(Int)
module Box = Provider.MakeBox(struct let init = 40 end)
let () =
  let m = IntMap.add 1 "a" IntMap.empty in
  let found = match IntMap.find_opt 1 m with Some s -> s | None -> "none" in
  let missing = match IntMap.find_opt 2 m with Some s -> s | None -> "none" in
  Printf.printf "%s,%s,%d\n" found missing (Box.get ())"#,
            ),
            (
                "provider.ml",
                r#"module MakeBox (X : sig val init : int end) = struct
  let get () = X.init + 1
end"#,
            ),
        ],
        "a,none,41\n",
    );
}

#[test]
fn adr0083_i4_nested_and_functor_percent_extern_and_c_stub_error() {
    run_ocaml_sources(
        &[(
            "main.ml",
            r#"module M = struct
  external id : 'a -> 'a = "%identity"
end
module MakeId (X : sig type t end) = struct
  external cast : 'a -> 'b = "%identity"
end
module I = MakeId(struct type t = int end)
let () =
  let r =
    let module Local = struct
      external id2 : 'a -> 'a = "%identity"
    end in
    Local.id2 9
  in
  Printf.printf "%d,%d,%d\n" (M.id 7) (I.cast 8) r"#,
        )],
        "7,8,9\n",
    );

    let mods_nested = std::thread::Builder::new()
        .stack_size(128 * 1024 * 1024)
        .spawn(|| {
            compile_program(
                &FRONTEND,
                &[SourceText::utf8(
                    "bad_nested.ml",
                    "module N = struct external f : int -> int = \"my_c_stub\" end\nlet () = print_int (N.f 1)\n",
                )],
            )
        })
        .expect("spawn")
        .join()
        .expect("join")
        .expect("compile nested C stub per ADR 0107");
    mimoid_lang_common::harness::assert_e2e_wasm_and_native_traps(
        &mods_nested,
        "unsupported external `my_c_stub`",
    );
}

#[test]
fn root_adr0056_i5_transitive_include_preserves_nested_constructor() {
    run_ocaml_sources(
        &[
            (
                "parser.ml",
                "module State = struct\n  type t = Partial of int\nend\n",
            ),
            (
                "facade.ml",
                r#"module Unbuffered = struct include Parser end
include Unbuffered
let make x = State.Partial x
"#,
            ),
            (
                "main.ml",
                "let () = match Facade.make 42 with Facade.State.Partial n -> print_int n; print_newline ()\n",
            ),
        ],
        "42\n",
    );
}
