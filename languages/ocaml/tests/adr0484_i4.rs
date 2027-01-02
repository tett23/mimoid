//! ADR 0484 I4. The compiler reads the library once in a process, so this is the only test here.

use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::library_tree::parsed_texts;
use mimoid_ocaml::lower::FRONTEND;
use std::path::Path;

#[test]
fn adr0484_i4_library_texts_are_not_parsed() {
    let programs = [
        "let () = print_endline \"hi\"\n",
        "let names = Hashtbl.create 4
let () =
  List.iter (fun (k, v) -> Hashtbl.replace names k v) [ (1, \"one\"); (4, \"four\") ];
  Hashtbl.iter (fun k v -> Printf.printf \"%d %s\\n\" k v) names;
  Format.printf \"%d %5.2f@.\" (Hashtbl.length names) 1.5
",
    ];
    for program in programs {
        compile_program(&FRONTEND, &[(Path::new("main.ml"), program)]).expect("compile");
        assert_eq!(parsed_texts(), 0, "{program}");
    }
}
