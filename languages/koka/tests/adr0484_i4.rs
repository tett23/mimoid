//! ADR 0484 I4. The compiler reads the library once in a process, so this is the only test here.

use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::library_tree::parsed_texts;
use std::path::Path;

#[test]
fn adr0484_i4_library_texts_are_not_parsed() {
    let programs = [
        "fun main()\n  println(\"hi\")\n",
        "import std/data/linearmap
import std/text/parse

fun main()
  val squares = [1,2,3].map(fn(x) x * x)
  val names = [(1,\"one\"),(4,\"four\")]
  squares.flatmap-maybe(fn(x) names.lookup(fn(k) k == x)).join(\", \").println
  println(\"12 rest\".starts-with(pnat).is-just)
",
    ];
    for program in programs {
        compile_program(&FRONTEND, &[(Path::new("main.kk"), program)]).expect("compile");
        assert_eq!(parsed_texts(), 0, "{program}");
    }
}
