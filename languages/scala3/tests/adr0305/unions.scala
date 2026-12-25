class A(val n: Int) { override def toString = "A" + n }
class B(val s: String) { override def toString = "B" + s }
case class C(x: Double)
enum Color { case Red, Green }
enum Shape { case Circle(r: Double); case Sq(s: Int) }
trait T { def f(x: Any): Any }
class T1 extends T { def f(x: Any): Any = x match { case n: Int => n + 1; case o => o } }
object O { val any: Any = 3; var v: Any = "v"; def id(x: Any) = x }
def ab(x: A | B): String = x match { case a: A => "a" + a.n; case b: B => "b" + b.s }
def either(x: Int): A | B = if x == 0 then new A(1) else new B("q")
def three(x: Int | String | Boolean): Int = x match { case n: Int => n; case s: String => s.length; case b: Boolean => 0 }
def opt(x: Option[Any]): String = x match { case Some(n: Int) => "int" + n; case Some(s) => "some " + s; case None => "none" }
def nul(x: String | Null): String = if x == null then "nil" else "has"
def sh(a: Any): String = a match { case Shape.Circle(r) => "circle " + r; case Shape.Sq(s) => "sq " + s; case Color.Red => "red"; case c: Color => "color " + c; case x: (Int => Int) => "fn"; case _ => "?" }
def nested(a: Any): Any = a match { case x: Any if x == 1 => List(x, "n"); case x => (x, x) }
class Gen[X](val x: X)
def last(xs: Any*): Int = 1
@main def main(): Unit = {
  println(ab(new A(4))); println(ab(new B("z"))); println(either(0)); println(either(1)); println(either(0) == either(0))
  val e: Any = either(1); println(e)
  println(three(5)); println(three("four")); println(three(true))
  println(opt(Some(3))); println(opt(Some("k"))); println(opt(None)); println(nul(null)); println(nul("a"))
  println(sh(Shape.Circle(2))); println(sh(Shape.Sq(3))); println(sh(Color.Red)); println(sh(Color.Green)); println(sh((x: Int) => x)); println(sh(3))
  println(nested(1)); println(nested("w"))
  val t: T = new T1; println(t.f(3)); println(t.f("s")); println(t.f(t.f(1)))
  println(O.any); println(O.v); O.v = 4.5; println(O.v); println(O.id('c')); println(O.id(O.any) == 3)
  val g = new Gen[Any](5); println(g.x); println(new Gen("x").x)
  val m: Any = try { throw new RuntimeException("boom") } catch { case r: RuntimeException => r.getMessage; case _: Throwable => 3 }
  println(m)
  val arr: Array[Any] = Array(1, "b"); println(arr(0)); arr(0) = 2.5; println(arr(0)); println(arr(1))
  val h = List[Any](1, "a", 'c').map(x => x match { case n: Int => n * 2; case s => s }); println(h)
  println(List(Some(1), None, Some("x")))
  println((1, "a") == (1, "a")); val p: Any = (1, "a"); println(p == (1, "a")); println(p.toString)
  println(p.equals(p)); val i: Any = 1; println(i.equals(1L)); println(i.equals(1))
  var k = 0; while k < 2 do { val z: Any = k; if z == 1 then println("one"); k += 1 }
  val f = (x: Any) => x match { case s: String => s; case _ => "no" }; println(f("yes")); println(f(1))
  println(Some[Any](1) == Some(1)); println(List[Any](1, "a") == List(1, "a"))
  val n: Any = null; println(n); println(n == null); println(n match { case s: String => "s"; case null => "nul" })
  val c: Any = C(1.5); c match { case C(x) => println(x + 1) }
  val fl: Any = 1.1f; println(fl); println(fl == 1.1f); println(fl == 1.1)
  lazy val lz: Any = 9; println(lz)
  def loc(a: Any, b: Int = 2): Any = if b > 5 then a else loc(a, b + 1); println(loc("deep", 0))
  println(if k == 2 then List(1) else List("a"))
}
