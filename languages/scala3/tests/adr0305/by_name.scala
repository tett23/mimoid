def twice[A](x: => A): String = "" + x + x
def orElse[A](o: Option[A], d: => A): A = o match { case Some(v) => v; case None => d }
def has[A](xs: List[A], x: => A): Boolean = xs.contains(x)
class Lazy[A](f: => A) { def get2: A = f; def text: String = "l" + f; def eq(x: => A): Boolean = f == x }
trait Mon[A] { def zero: A; def or(a: => A): String = "" + a + zero }
given Mon[String] with { def zero: String = "0" }
def om[A](a: => A)(using m: Mon[A]): String = m.or(a)
object Main { def main(args: Array[String]): Unit = {
  println(twice("a")); println(twice({ println("e"); 2.5 })); println(orElse(None, "d")); println(orElse(Some(1.5), 2.5))
  println(has(List("a", "b"), "b" + "")); println(has(List(1, "a"), "a"))
  val l = new Lazy("q"); println(l.text); println(l.get2); println(l.eq("q" + "")); println(om("s")); println(Some("a").getOrElse("b")); println((None: Option[Any]).getOrElse(2.5))
} }
