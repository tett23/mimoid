case class P(x: Int, s: String)
enum Color { case Red, Green }
def show[A](x: A): String = "<" + x + ">"
def same[A](x: A, y: A): Boolean = x == y
def twice[A](x: A): String = show(x) + show(x)
def boxed[A](x: A): Any = x
def list[A](x: A, n: Int): List[A] = if n <= 0 then Nil else x :: list(x, n - 1)
def pair[A, B](a: A, b: B): String = show((a, b))
def nested[A](x: A): String = {
  def inner[B](y: B): String = s"$x/$y"
  inner(List(x)) + inner(1.5)
}
def kind[A](x: A): String = x match {
  case n: Int => "int " + (n + 1)
  case s: String => "string " + s
  case p: P => "P " + p.x
  case xs: List[_] => "list"
  case _ => "other " + x
}
def first[A](xs: List[A], default: A): A = xs match { case h :: _ => h; case Nil => default }
def count[A](xs: List[A], x: A): Int = {
  var n = 0
  for y <- xs do if y == x then n += 1
  n
}
object Main {
  def main(args: Array[String]): Unit = {
    println(show(1)); println(show("a")); println(show(2.0)); println(show('c')); println(show(true))
    println(show(P(1, "x"))); println(show(List(1.5, 2.0))); println(show(Some("q"))); println(show(())); println(show(null))
    println(show(Color.Red)); println(show(1.5f)); println(show(5L)); println(show((1, "b")))
    println(same("ab", "a" + "b")); println(same(1.5, 1.5)); println(same(P(1, "x"), P(1, "x"))); println(same(List("a"), List("a" + "")))
    println(same[Any](1, "a")); println(same[Any](1, 1.0)); println(same(Color.Red, Color.Green))
    println(twice("z")); println(boxed("b")); println(boxed(2.5)); println(boxed(P(2, "y")))
    println(list("a", 2)); println(show(list(2.5, 2)))
    println(pair(1, "x")); println(pair(List(1.0), 'c'))
    println(nested("n")); println(nested(3.0))
    println(kind(1)); println(kind("s")); println(kind(P(4, "p"))); println(kind(List(1))); println(kind(2.5))
    println(kind[Any]("any")); println(kind[Any](7))
    println(List(1, "a").contains("a")); println(List(1, "a").contains(2)); println(List("a", "b").contains("a" + ""))
    println(Some("a").contains("a" + "")); println(List(1.5).contains(1.5)); println(List(P(1, "a")).contains(P(1, "a")))
    println(first(List("f"), "g") + "!"); println(first(Nil, 2.5))
    println(count(List("a", "b", "a"), "a")); println(count(List(1.0, 2.0), 2.0))
    val f = show[String]
    println(f("fn")); println(List("m", "n").map(show)); println(List(1.0, 2.0).map(show(_)))
    println(List("m").map(x => show(x)))
    println(show(boxed("w"))); println(boxed(boxed(3)))
  }
}
