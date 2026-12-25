def t(s: String): Int = s match { case "t" => 1; case null => 2; case _ => 3 }
def u(s: String): Int = s match { case "t" => 1; case "uu" => 4; case _ => 3 }
def p(s: Option[String]): Int = s match { case Some("t") => 1; case Some(_) => 2; case None => 3 }
@main def main(): Unit = {
  val f: (Int, Int) => Int = { case (1, b) => b; case _ => 0 }
  println(f(1, 3)); println(f(2, 3))
  val g: (Int, String, Double) => String = { case (a, "x", d) => "x" + a + d; case (a, s, _) => s + a }
  println(g(1, "x", 2.5)); println(g(2, "y", 2.5))
  println(List((1, 2), (3, 4)).map { case (a, b) => a + b })
  val s: String = null
  println(t(s)); println(t("t")); println(t("z")); println(u(s)); println(u("uu")); println(p(Some(s))); println(p(Some("t")))
  println(s == "t"); println("t" == s); println(s == null); println(s != "t"); println("t".equals(s)); println(s == s)
}
