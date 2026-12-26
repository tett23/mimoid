class Box(v: => Any) { def get: Any = v }
trait Sh { def m(x: => Any): String }
class A extends Sh { def m(x: => Any): String = "A" + x }
class Symbolic {
  def ??(x: => Any): String = x.toString
  def =?(x: => Any): String = x.toString
}
object Main {
  def show(x: => Any): String = x match
    case i: Int => "int " + i
    case d: Double => "dbl " + d
    case s: String => "str " + s
    case _ => "other " + x
  def pick(c: Boolean, x: => Int | String, y: => Any): Any = if c then x else y
  def gen[T](n: Int, x: => T): List[T] = if n == 0 then Nil else x :: gen(n - 1, x)
  def lng(x: => Long): Long = x * 2
  def dbl(x: => Double): Double = x / 2
  def pass(x: => Any): String = show(x)
  def nul(x: => String): Boolean = x == null
  def main(a: Array[String]): Unit = {
    var k = 0
    println(show({ k += 1; k })); println(show(1.5)); println(show("a")); println(show(List(1, 2)))
    println(k)
    println(pick(true, 3, 4.5)); println(pick(false, "z", 4.5)); println(pick(true, "z", 'c'))
    println(gen(2, { k += 1; k })); println(gen[Any](2, 2.0))
    println(lng(3)); println(dbl(3)); println(pass('q')); println(pass(7L))
    println(new Box(5).get); println(new A().m(true)); println((new A: Sh).m(2.5))
    println(nul(null)); println(nul("x"))
    println((None: Option[Any]).getOrElse(3)); println((Some(2): Option[Any]).getOrElse("n"))
    println(Some(1).fold("none": Any)(x => x))
    println(show(if k > 0 then 1 else "s"))
    println(new Symbolic() ?? 1)
    println(new Symbolic() ?? { if k > 0 then 2 else "s" })
    println(new Symbolic() =? 1 + 2)
  }
}
