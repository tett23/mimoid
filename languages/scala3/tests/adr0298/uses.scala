def ev(k: Int): Int = { println("ev"); k }
def p(s: String): Unit = println(s)
def n(k: Int): Unit = println(k)
def twice(x: => Int): Int = x + x
def none(x: => Int): Int = 0
def through(x: => Int): Int = twice(x) + none(x)
def kept(x: => Int): Int = { val v = x; v + v }
def once(x: => Int): Int = { lazy val v = x; v + v }
def repeat(k: Int)(body: => Unit): Unit = if k > 0 then { body; repeat(k - 1)(body) }
def asLong(x: => Long): Long = x + x
def real(x: => Double): Double = x + x
class Late(x: => Int) {
  def get: Int = x
  def sum: Int = x + this.get
}
class Later(y: => Int) extends Late(y + 1) {
  def both: Int = get + y
}
def closure(x: => Int): () => Int = () => x
def text(x: => Int): String = s"<$x|${x + 1}>"
def run(): Unit = {
  n(twice(ev(1)))
  n(through(ev(2)))
  n(kept(ev(3)))
  n(once(ev(4)))
  var i = 0
  repeat(3) { i += 1; n(i) }
  n(twice({ i += 1; i }))
  println(asLong(ev(5)))
  println(real(1))
  val late = new Late(ev(6))
  p("made")
  n(late.get)
  n(late.sum)
  n(new Later(ev(7)).both)
  val f = closure(ev(8))
  n(f() + f())
  p(text(ev(9)))
  val xs = scala.collection.immutable.List.fill(3)({ i += 1; i })
  p(xs.toString)
}
@main def main(): Unit = run()
