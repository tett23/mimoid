//! ADR 0484 I4. The compiler reads the library once in a process, so this is the only test here.

use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::library_tree::parsed_texts;
use std::path::Path;

#[test]
fn adr0484_i4_library_texts_are_not_parsed() {
    let programs = [
        "module Main\n\nprintfn \"hi\"\n",
        "module Main

let squares = List.map (fun x -> x * x) [ 1; 2; 3 ]
let names = Map.ofList [ (1, \"one\"); (4, \"four\") ]
let found = Seq.choose (fun x -> Map.tryFind x names) squares
printfn \"%d %s\" (Array.length [| 1; 2 |]) (String.concat \", \" found)
",
    ];
    for program in programs {
        compile_program(&FRONTEND, &[(Path::new("Main.fs"), program)]).expect("compile");
        assert_eq!(parsed_texts(), 0, "{program}");
    }
}
