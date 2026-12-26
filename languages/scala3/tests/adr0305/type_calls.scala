import scala.collection.immutable.List
object Util {
  def join[A](xs: List[A], sep: String): String = xs match {
    case Nil => ""
    case h :: Nil => "" + h
    case h :: t => "" + h + sep + join(t, sep)
  }
  def index[A](xs: List[A], x: A): Int = {
    def go(ys: List[A], i: Int): Int = ys match {
      case Nil => -1
      case h :: t => if h == x then i else go(t, i + 1)
    }
    go(xs, 0)
  }
  def distinct[A](xs: List[A]): List[A] = xs.foldLeft(List.empty[A])((acc, x) => if acc.contains(x) then acc else x :: acc).reverse
  def group[K, V](xs: List[(K, V)], k: K): List[V] = xs.filter(p => p._1 == k).map(p => p._2)
  def lines[A, B](f: A => B)(xs: List[A]): String = xs.map(x => s"$x -> ${f(x)}").foldLeft("")((a, b) => a + b + ";")
  def orElse[A](o: Option[A], d: A): String = o match { case Some(x) => "some " + x; case None => "none " + d }
  def compose[A, B, C](f: A => B, g: B => C, x: A): String = "" + x + f(x) + g(f(x))
}
object Main {
  import Util._
  def main(args: Array[String]): Unit = {
    println(join(List(1.0, 2.5), ", ")); println(join(List("a", "b"), "-")); println(Util.join(List('a'), ""))
    println(index(List("x", "y"), "y" + "")); println(index(List(1.5, 2.5), 2.5)); println(distinct(List("a", "b", "a" + "")))
    println(group(List(("k", 1.5), ("j", 2.5), ("k" + "", 3.5)), "k"))
    println(lines((s: String) => s.length)(List("a", "bb")))
    println(orElse(Some("v"), "d")); println(orElse(None, 1.5)); println(orElse(Some("w"), "z"))
    println(compose((x: Int) => x + 0.5, (d: Double) => d.toString + "!", 1))
    val x = 1
    def h = x + 1
    println(h)
    def g[T](t: T) = "" + t + x
    println(g("t")); println(g(2.5))
    val fs = List[String => String](g(_), g[String])
    println(fs.map(f => f("f")))
    var acc = List.empty[Any]
    acc = "a" :: acc; acc = 1 :: acc
    println(acc); println(acc.contains(1)); println(acc.contains(2.0))
    println(acc.map(v => "v" + v)); println(distinct(1 :: acc))
    for (a, b) <- List((1, "x"), (2, "y")) do println(join(List(a), "") + join(List(b), ""))
    println(Some(List("q")) == Some(List("q" + ""))); println(index(List(Some("s")), Some("s" + "")))
    println(List(List(1.5), Nil).contains(Nil)); println(join(List(null, "z"), ","))
  }
}
