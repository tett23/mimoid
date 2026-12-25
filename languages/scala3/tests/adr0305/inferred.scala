case class P(x: Int, y: Int) { def sum(): Int = x + y }
case class C(r: Double)
case class Pair[A, B](a: A, b: B)
case class Unit0()
trait Animal { def name: String }
class Dog(val n: Int) extends Animal { def name: String = "dog" + n }
class Named(n: String) { override def toString: String = "<" + n + ">" }
class Id(val k: Int, val note: String) {
  override def equals(that: Any): Boolean = that match {
    case o: Id => o.k == k
    case _ => false
  }
}
sealed trait Tree[+A]
case class Node[A](l: Tree[A], v: A, r: Tree[A]) extends Tree[A]
case object Leaf extends Tree[Nothing]
enum Color { case Red, Green; case Mix(a: Double, b: Color) }
enum Shown { case A(n: Int); override def toString: String = "shown" }
case class Failed(code: Int) extends Exception("code " + code)

object Main {
  var total = 0.0
  def f(s: String) = println("a " + s)
  def names(xs: List[Animal]): Int = xs.map(a => a.name.length).foldLeft(0)((a, b) => a + b)
  def half(d: Double): Double = d / 2
  def infer(n: Int) = if n > 0 then "pos" else "neg"
  def fact(n: Int): Int = if n <= 1 then 1 else n * fact(n - 1)
  def opt(n: Int) = if n > 0 then Some(n * 0.5) else None
  def apply2[A, B](x: A)(f: A => B): B = f(x)
  def add(a: Int)(b: Int) = a + b
  def insert(t: Tree[Int], n: Int): Tree[Int] = t match {
    case Node(l, v, r) => if n < v then Node(insert(l, n), v, r) else Node(l, v, insert(r, n))
    case _ => Node(Leaf, n, Leaf)
  }
  def main(args: Array[String]): Unit = {
    f("xy")
    val t = true
    val q = 'q'
    val h = 1.5
    println("b " + t); println("b " + q); println("b " + h)
    println(P(1, 2))
    var x: Int = 2147483647
    println(x + 1)
    x += 1
    println(x)
    println(-x)
    println(x * 3L)
    println((x + 0L).toInt - 1)
    println(1 << 33); println(1L << 33); println(-1 >>> 28); println(-1L >>> 60); println(-8 >> 1)
    println(65536 * 65536)
    println((1, 2.5)._2 + 1.0 == 3.5)
    val c = C(2.5)
    println(c.r * c.r == 6.25)
    val a = "a"
    println(a + "x" == a + "x")
    println(P(1, 2) == P(1, 2)); println(P(1, 2) != P(1, 3))
    println(List(P(1, 2)).head.sum())
    List(1, 2).foreach(x => println(x))
    val i = 1
    val d: Double = i
    println(d); println(half(3)); println(List(1, 2.5)); println(List(d, 2.0))
    println(names(List(new Dog(1), new Dog(22))))
    println(names(new Dog(1) :: Nil))
    val xs = List("p", "q")
    println(xs); println(xs.map(s => s + "!")); println(xs.map(_ + "?")); println(xs == List("p", "q"))
    println(Nil); println(List(1).tail); println(xs.headOption); println(xs.find(_ == "z"))
    println(Some(P(3, 4))); println((1, "a")); println((1, 'c', 2.0)); println(()); println(null)
    println(Pair("k", List(Some(1), None))); println(Unit0())
    println(new Named("n")); println("" + new Named("m"))
    println(new Id(1, "a") == new Id(1, "b")); println(new Id(1, "a").equals(new Id(2, "a")))
    val dog = new Dog(3)
    println(dog == dog); println(dog == new Dog(3))
    println(Color.Red); println(Color.Mix(1, Color.Green)); println(Color.Red == Color.Green)
    println(Color.Mix(0.5, Color.Red) == Color.Mix(0.5, Color.Red)); println(Shown.A(1))
    println(insert(insert(insert(Leaf, 2), 1), 3)); println(insert(Leaf, 1) == insert(Leaf, 1))
    total += 0.5
    total += 1
    println(total)
    println(infer(1)); println(fact(13)); println(opt(3)); println(opt(-1))
    println(apply2(3)(n => n * 1.5)); println(apply2("s")(s => s.length + 1)); println(add(1)(2))
    val g = (n: Int) => n + 0.5
    println(g(1)); println(xs.foldLeft("")((acc, s) => acc + s))
    try { throw new IllegalArgumentException("bad") } catch { case e: Exception => println(e) }
    try { throw Failed(3) } catch { case e: Failed => println(e); println(e.getMessage) }
    println(new RuntimeException("r").toString)
    val r = 2.0 match { case 1 => "one"; case 2 => "two"; case _ => "other" }
    println(r)
    val s = "v" match { case y: String => y + "w" }
    println(s)
    println(Some(1).getOrElse(5)); println(Some(List(1)).getOrElse(Nil))
    val (m, n) = (1, "two")
    println(n + m)
    println(s"$n ${c.r} ${P(5, 6)} $t")
    println(t & false); println(t | false); println(t ^ t)
    val arr = new Array[Double](2)
    arr(0) = 1
    arr(1) += 2.5
    println(arr(0) + arr(1))
    var ch = 'a'
    println(ch + 1); println("" + ch)
    val fl = List(1.0, 0.1 + 0.2).map(v => v * 2)
    println(fl)
    println(List(List(1), Nil)); println(List((1, "x")).map(p => p._2 + p._1))
    println(apply2(P(1, 2)) { case P(u, v) => s"$u-$v" })
    println(0.0 == -0.0); println(0.0 / 0.0 == 0.0 / 0.0)
    val lng = 9000000000L
    println(lng + 1); println(lng.toInt); println(List(lng))
    println(eqs(List(1, 2), List(1, 2)))
  }
  def eqs(a: List[Int], b: List[Int]) = a == b
}
