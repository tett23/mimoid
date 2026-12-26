use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use mimoid_scala3::lower::FRONTEND;
use std::path::Path;

#[test]
fn adr0359_i4_i5_a3_copies_arrays_like_java() {
    let source = r#"@main def main(): Unit = {
  val xs = Array(1, 2, 3, 4)
  System.arraycopy(xs, 0, xs, 1, 3)
  println(xs(3))
  java.lang.System.arraycopy(xs, 1, xs, 0, 3)
  println(xs(2))
  System.arraycopy(xs, 4, xs, 4, 0)
  try System.arraycopy(xs, 0, xs, 2, 3)
  catch { case e: IndexOutOfBoundsException => println(xs(2)) }
  val absent: Array[Int] = null
  try System.arraycopy(absent, 0, xs, 0, 1)
  catch { case e: NullPointerException => println("null") }
  val letters: Array[AnyRef] = Array[AnyRef]("a", "b")
  System.arraycopy(letters, 0, letters, 1, 1)
  println(letters(1))
}"#;
    let mods = compile_program(&FRONTEND, &[(Path::new("Main.scala"), source)]).expect("compile");
    assert_e2e_without_and_with_optimization(&mods, "3\n3\n3\nnull\na\n");
}
