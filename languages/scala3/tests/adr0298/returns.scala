def late(c: Boolean, x: => Int): Int = if c then x + x else 0
def f(o: Option[Int]): Int =
  val v = o.getOrElse(return -1)
  v * 2
def g(c: Boolean): Int =
  var k = 0
  val r = late(c, { k += 1; if k == 2 then return 100 + k; k })
  r + k
def h(o: Option[Int]): String =
  for i <- List(1, 2, 3) do
    val v = o.getOrElse { return s"none at $i" }
    if v == i then return s"found $i"
  "end"
def t(o: Option[Int]): Int =
  try o.getOrElse(throw new Exception("no")) + o.fold(return 7)(_ + 1)
  catch case e: Exception => -5
  finally println("fin")
def p(xs: List[Int], d: => Int): List[Int] = xs.map(_ + d)
def q(x: => (Int, Int)): Int = x match { case (a, b) => a - b }
class Deferred(use: Boolean) {
  def ??(x: => Int): Int = if use then x else 3
}
def symbolic(c: Deferred): Int =
  (c ?? { return 7 }) * 2
@main def main(): Unit =
  println(f(Some(4))); println(f(None))
  println(g(true)); println(g(false))
  println(h(Some(2))); println(h(None)); println(h(Some(9)))
  println(t(Some(1))); println(t(None))
  println(p(List(1, 2), { println("d"); 10 }))
  println(q({ println("q"); (5, 3) }))
  println(scala.collection.immutable.List.fill(2)(late(true, 3)))
  println(symbolic(new Deferred(true)))
  println(symbolic(new Deferred(false)))
