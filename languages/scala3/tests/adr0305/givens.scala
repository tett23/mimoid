trait Show[A] { def show(a: A): String; def two(a: A): String = "2" + a; def all(xs: List[A]): String = xs.map(x => show(x) + x).foldLeft("")((a, b) => a + b) }
given opt[A](using s: Show[A]): Show[Option[A]] with { def show(x: Option[A]): String = x match { case Some(v) => "" + x + s.two(v); case None => "none" } }
given Show[String] with { def show(x: String): String = "" + x }
given dbl: Show[Double] with { def show(x: Double): String = "d" + x }
given pair[A, B](using a: Show[A], b: Show[B]): Show[(A, B)] with { def show(x: (A, B)): String = "" + x + a.show(x._1) + b.two(x._2) }
given lst[A](using s: Show[A]): Show[List[A]] = new Show[List[A]] { def show(x: List[A]): String = "" + x + s.all(x) }
class S2[A] extends Show[Option[A]] { def show(x: Option[A]): String = "" + x }
def pr[A](a: A)(using s: Show[A]): String = s.show(a) + "!" + s.two(a)
def cb[A: Show](a: A): String = summon[Show[A]].two(a)
def nest[A](a: A)(using Show[A]): String = pr((Some(a): Option[A], List(a)))
object Main { def main(args: Array[String]): Unit = { val o: Option[String] = Some("a"); println((new S2[String]).show(o)); println((new S2[String]).two(o))
  println(pr("s")); println(pr(o)); println(pr(1.5)); println(pr((1.5, "z"))); println(pr(List("p", "q"))); println(cb(2.5)); println(cb(List(1.5)))
  println(pr((List("a"), 2.5))); println(nest("n")); println(nest(2.5)) } }
