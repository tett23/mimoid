//! ADR 0484 I4. The compiler reads the library once in a process, so this is the only test here.

use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::library_tree::parsed_texts;
use mimoid_scala3::lower::FRONTEND;
use std::path::Path;

#[test]
fn adr0484_i4_library_texts_are_not_parsed() {
    let programs = [
        "object Main:\n  def main(args: Array[String]): Unit = println(\"hi\")\n",
        "object Main:
  def main(args: Array[String]): Unit =
    val squares = List(1, 2, 3).map(x => x * x)
    val names = Map(1 -> \"one\", 4 -> \"four\")
    println(squares.flatMap(x => names.get(x)).mkString(\", \"))
",
    ];
    for program in programs {
        compile_program(&FRONTEND, &[(Path::new("Main.scala"), program)]).expect("compile");
        assert_eq!(parsed_texts(), 0, "{program}");
    }
}
