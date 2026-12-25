def ev(k: Int): Int = { println("ev"); k }
def p(s: String): Unit = println(s)
def n(k: Int): Unit = println(k)
class Cell(val head: Int, rest: => Cell) { lazy val tail: Cell = rest }
def from(k: Int): Cell = new Cell(k, from(k + 1))
def walk(c: Cell, k: Int, sum: Long): Long = if k == 0 then sum else walk(c.tail, k - 1, sum + c.head)
class Base(x: => Int) { def show: Int = x }
trait Run { def go(): Int }
def anon(x: => Int): Run = new Run { def go(): Int = x + x }
class Both { def apply(c: Boolean)(x: => Int): Int = if c then x + x else 0 }
abstract class Op { def apply(x: => Int): Int }
class Twice extends Op { def apply(x: => Int): Int = x + x }
case class Pair(a: Int, b: Int) { def pick(c: Boolean, x: => Int): Int = if c then a else x }
enum E { case A, B; def or(x: => Int): Int = if this == E.A then 1 else x }
object Cond { def apply(c: Boolean)(x: => String): Option[String] = if c then Some(x) else None }
def whileDo(c: => Boolean)(body: => Unit): Unit = if c then { body; whileDo(c)(body) }
def fn(x: => (Int => Int)): Int = x(1) + x(2)
def opt(x: => Option[Int]): Int = x match { case Some(k) => k; case None => 0 }
def arr(x: => Array[Int]): Int = x(0) + x.length
def rec(x: => Int, k: Int): Int = if k == 0 then x else rec(x + 1, k - 1)
def str(x: => String): String = x + x
def run(): Unit = {
  n(from(ev(3)).tail.tail.head)
  println(walk(from(0), 1000000, 0L))
  n(new Base(ev(1)).show)
  val r = anon(ev(2))
  p("made")
  n(r.go())
  val t: Op = new Twice
  n(t(ev(3)))
  val both = new Both
  n(both(true)(ev(3)))
  n(both(false)(ev(3)))
  n(Pair(1, 2).pick(true, ev(4)))
  n(Pair(1, 2).pick(false, ev(4)))
  n(E.A.or(ev(5)))
  n(E.B.or(ev(5)))
  println(Cond.apply(false)(throw new RuntimeException("x")).isEmpty)
  println(Cond.apply(true)("some").getOrElse("none"))
  var i = 0
  var total = 0
  whileDo(i < 3) { i += 1; total += i }
  n(total)
  n(fn({ p("f"); x => x * 10 }))
  n(fn(_ + 1))
  n(opt({ p("o"); Some(3) }))
  n(arr({ p("arr"); Array(4, 5) }))
  n(rec(ev(1), 1000))
  p(str({ p("s"); "ab" }))
  val xs = List(1, 2, 3)
  n(xs.map(k => opt(if k > 1 then Some(ev(k)) else None)).sum)
  val w = twice2 { ev(9) }
  n(w)
  val m: Either[String, Int] = Left("e")
  n(m.getOrElse(ev(8)))
}
def twice2(x: => Int): Int = x + x
@main def main(): Unit = run()
