trait Show[A] { def show(a: A): String }
given Show[Int] with { def show(a: Int): String = "i" + a }
given [A](using s: Show[A]): Show[List[A]] with { def show(xs: List[A]): String = xs match { case Nil => "."; case h :: t => s.show(h) + show(t) } }
def pr[A](a: A)(using s: Show[A]): String = s.show(a) + a
trait Monoid[A] { def empty: A; def add(a: A, b: A): A; def all(xs: List[A]): String = "" + xs.foldLeft(empty)((x, y) => add(x, y)) }
object StrM extends Monoid[String] { def empty = ""; def add(a: String, b: String) = a + b }
class PairM[A, B](a: Monoid[A], b: Monoid[B]) extends Monoid[(A, B)] {
  def empty = (a.empty, b.empty)
  def add(x: (A, B), y: (A, B)) = (a.add(x._1, y._1), b.add(x._2, y._2))
}
object DblM extends Monoid[Double] { def empty = 0.0; def add(a: Double, b: Double) = a + b }
sealed trait Expr[+A]
case class Lit[A](a: A) extends Expr[A]
case class Add[A](l: Expr[A], r: Expr[A]) extends Expr[A]
def ev[A](e: Expr[A]): String = e match { case Lit(a) => "" + a; case Add(l, r) => ev(l) + "+" + ev(r) }
class Node[A](val v: A, val next: Option[Node[A]]) { def all: String = "" + v + (next match { case Some(n) => "," + n.all; case None => "" }) }
class Cache[K, V] {
  private var m: List[(K, V)] = Nil
  def put(k: K, v: V): Unit = { m = (k, v) :: m }
  def find(k: K): Option[V] = { def go(xs: List[(K, V)]): Option[V] = xs match { case Nil => None; case (a, b) :: t => if a == k then Some(b) else go(t) }; go(m) }
  def dump: String = "" + m
}
trait ShowMethod { def show[A](a: A): String }
object ShowObject extends ShowMethod { def show[A](a: A): String = "" + a }
object Main {
  def run[A](f: () => A): String = "" + f()
  def main(args: Array[String]): Unit = {
    println(pr(List(1, 2))); 
    println(StrM.all(List("a", "b"))); println(DblM.all(List(1.0, 2.5))); println(new PairM(StrM, DblM).all(List(("a", 1.5), ("b", 2.0))))
    println(ev(Add(Lit("x"), Lit("y")))); println(ev(Add(Lit(1.5), Lit(2.5))))
    println(new Node("a", Some(new Node("b", None))).all)
    val c = new Cache[String, Double]; c.put("a", 1.5); c.put("b" + "", 2.5); println(c.find("a" + "")); println(c.find("z")); println(c.dump)
    println(run(() => "r")); println(run(() => 1.5)); println(run(() => List("z")))
    var r: Any = 1; r = "two"; println(r); r = 2.5; println(r)
    val fs: List[Any => String] = List((x: Any) => "f" + x); println(fs.map(f => f("q")))
    println(ShowObject.show(1)); println(ShowObject.show("s"))
    val poly: ShowMethod = ShowObject; println(poly.show(List(1, 2)))
  }
}
