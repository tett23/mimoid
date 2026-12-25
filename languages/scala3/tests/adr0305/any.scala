case class P(x: Int, y: String)
class Dog(val n: Int)
trait Animal { def name: String }
class Cat(val name: String) extends Animal
case class Named(name: String) extends Animal
class E(val k: Int) { override def equals(o: Any): Boolean = o match { case e: E => e.k == k; case _ => false }; override def toString: String = "E" + k }
def kind(a: Any): Int = a match { case s: String => 1; case n: Int => 2; case _ => 3 }
def full(a: Any): String = a match {
  case null => "null"
  case 7 => "seven"
  case "x" => "ex"
  case true => "yes"
  case c: Char => "char " + c
  case n: Int => "int " + (n + 1)
  case n: Long => "long " + n
  case d: Double => "double " + (d + 0.5)
  case f: Float => "float " + f
  case b: Boolean => "bool " + !b
  case s: String => "str " + s.length
  case P(1, s) => "p1 " + s
  case p: P => "p " + p.x
  case None => "none"
  case Some(_) => "some"
  case Nil => "nil"
  case xs: List[Int] => "list " + xs.head
  case (_, _) => "pair"
  case a: Animal => "animal " + a.name
  case d: Dog => "dog " + d.n
  case () => "unit"
  case _ => "other"
}
def eq(a: Any, b: Any): Boolean = a == b
def un(x: Int | String): String = x match { case s: String => "s" + s; case n: Int => "n" + (n * 2) }
def pick(b: Boolean): Any = if b then 1 else "one"
def opt(b: Boolean): Any = if b then return 2.5 else ()
class Box(val v: Any) { var w: Any = v; def set(x: Any): Unit = w = x }
@main def main(): Unit = {
  println(kind("a")); println(kind(1)); println(kind(true))
  for a <- List[Any](null, 7, "x", true, 'c', 8, 9L, 1.5, 2.5f, false, "hello", P(1, "q"), P(2, "r"), None, Some(1), Nil, List(4, 5), (1, 2), new Cat("tom"), Named("n"), new Dog(3), ()) do println(full(a))
  println(eq(1, 1.0)); println(eq(1, 'a')); println(eq(97L, 'a')); println(eq("a", "a")); println(eq("a", 1)); println(eq(P(1, "a"), P(1, "a"))); println(eq(List(1), List(1))); println(eq(null, null)); println(eq(null, "a")); println(eq(new Dog(1), new Dog(1))); println(eq(new E(1), new E(1))); println(eq(new E(1), 1)); println(eq(0.0, -0.0)); println(eq(None, Some(1)))
  println(un("q")); println(un(4))
  println(pick(true)); println(pick(false)); println(opt(true)); println(opt(false))
  println(if kind(1) == 2 then 1 else 2.0); println(if kind(1) == 1 then 1 else 2.0)
  println(if kind(1) == 2 then 1 else "b")
  val v = kind(1) match { case 1 => 'a'; case 2 => 2L; case _ => "z" }
  println(v)
  println("v=" + v + s" $v")
  println(try { if kind(1) == 2 then throw new RuntimeException("x") else 5 } catch { case e: RuntimeException => e.getMessage + 1 })
  val xs = List(1, "a", 2.0, true); println(xs); for x <- xs do println(x)
  val b = new Box(1); println(b.v); b.set("s"); println(b.w); b.w = 'q'; println(b.w); println(b.v == 1); println(b.v == "1"); println(b.v != 1L)
  val f: Any => String = x => x.toString + "!"
  println(f(3)); println(f("t")); println(List[Any](1, 2).map(f)); println(Some(1): Any)
  val e: Any = new E(4); println(e); println(e == new E(4)); println(new E(4) == e); println(new E(5) == new E(5)); println(new E(5).equals(e)); println(new E(5).equals("a"))
  var q: Any = 1; q = "two"; println(q); q = List(P(1, "z")); println(q)
  val t: (Any, Int) = ("k", 2); println(t); println(t._1)
  val l2: List[Any] = 1 :: "b" :: Nil; println(l2); println(l2.length)
  val u: Any = { val z = 1 }; println(u)
  val w: Any = if kind(1) == 1 then 3; println(w)
  val g: Int => Any = n => if n == 0 then "zero" else n; println(g(0)); println(g(5))
}
