use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_ocaml::lower::FRONTEND;

fn compile(source: &str) -> Result<Vec<mimoid::frontend_ir::FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[SourceText::utf8("main.ml", source)])
}

#[test]
fn adr0397_i1_i2_a1_matches_closed_included_rows() {
    let source = r#"
type named = [ `Continue ]
type alias = named
type repeated = [ `Continue | `Marked of unit ]
type mixed = [ alias | repeated | `Status of int ]
let category = function
  | #alias as original -> (match original with `Continue -> "continue")
  | `Status code when code <= 199 -> "low status"
  | #mixed as original ->
      (match original with
      | `Continue -> "continue"
      | `Status code -> string_of_int code
      | `Marked () -> "marked")
  | `Other -> "other"
let () =
  List.iter (fun row -> print_endline (category row))
    [ `Continue; `Status 150; `Status 204; `Marked (); `Other ]
module Shadow = struct
  type mixed = [ `Replacement ]
  type nonrec mixed = [ mixed | `Addition ]
  let call = function #mixed -> "inner" | _ -> "outer"
end
let () = print_endline (Shadow.call `Replacement); print_endline (Shadow.call `Continue)
"#;
    assert_e2e_wasm_and_native(
        &compile(source).unwrap(),
        "continue\nlow status\n204\nmarked\nother\ninner\nouter\n",
    );
}

#[test]
fn adr0397_i3_a1_rejects_unresolved_or_conflicting_rows() {
    for declarations in [
        "type t = [ missing | `B ]",
        "type t = [ t | `A ]",
        "type 'a open_row = [> `A ] as 'a\ntype t = [ open_row | `B ]",
        "type first = [ `A ]\ntype t = [ first | `A of int ]",
        "type t = [ `A of int & string ]",
    ] {
        let source = format!("{declarations}\nlet f = function\n  | #t -> true\n  | _ -> false");
        let line = declarations.lines().count() + 2;
        let err = compile(&source).unwrap_err();
        assert!(
            err.contains(&format!("{line}:5: unsupported polymorphic variant `#t`")),
            "{err}"
        );
    }
}
