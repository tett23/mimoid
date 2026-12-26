use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use mimoid_scala3::lower::FRONTEND;
use std::path::Path;

#[test]
fn adr0359_i1_a1_overloads_keep_symbols() {
    let library = r#"case class Overloaded(tag: Int) {
  def unapply(x: String): Boolean = true
  def unapply(x: Int): Boolean = false
}"#;
    let main = r#"@main def main(): Unit = {
  val f = Overloaded(1)
  println(f.unapply("a"))
  println(f.unapply(1))
}"#;
    let modules = compile_program(&FRONTEND, &[
        (Path::new("Main.scala"), main),
        (Path::new("Overloaded.scala"), library),
    ]).expect("compile");
    assert_e2e_without_and_with_optimization(&modules, "true\nfalse\n");
}

#[test]
fn adr0359_i3_a2_delegates_in_order() {
    let source = r#"class Aux(val number: Int) {
  def this() = this(37)
  def this(label: String) = { this(); println(label); println(number) }
}
@main def main(): Unit = {
  println(new Aux().number)
  println(new Aux("outer").number)
}
"#;
    let modules = compile_program(&FRONTEND, &[(Path::new("Main.scala"), source)]).expect("compile");
    assert_e2e_without_and_with_optimization(&modules, "37\nouter\n37\n37\n");
}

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
