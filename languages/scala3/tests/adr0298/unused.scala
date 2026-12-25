def ev(k: Int): Int = { println("ev"); k }
def p(s: String): Unit = println(s)
def n(k: Int): Unit = println(k)
def unused(x: => Int): Int = 7
def choose(c: Boolean, x: => Int, y: => Int): Int = if c then x else y
class Log(val on: Boolean) {
  def write(text: => String): Unit = if on then p(text)
}
trait Shape {
  def area(scale: => Int): Int
}
class Flat extends Shape {
  def area(scale: => Int): Int = 0
}
class Square(side: => Int) extends Shape {
  def area(scale: => Int): Int = side * scale
}
extension (k: Int) {
  def orUse(other: => Int): Int = if k > 0 then k else other
  def |||(other: => Int): Int = if k > 0 then k else other
}
object Tools {
  def twoLists(c: Boolean)(x: => Int): Int = if c then x else 0
}
def generic[A](c: Boolean, x: => A, z: A): A = if c then x else z
def run(): Unit = {
  n(unused(ev(1)))
  n(choose(true, ev(1), ev(2)))
  n(choose(false, throw new RuntimeException("not used"), ev(2)))
  val quiet = new Log(false)
  val loud = new Log(true)
  quiet.write({ p("made"); "a" })
  loud.write({ p("made"); "b" })
  val shapes: List[Shape] = List(new Flat, new Square(ev(3)))
  for s <- shapes do n(s.area(ev(4)))
  n(1.orUse(ev(5)))
  n(0.orUse(ev(5)))
  n(1 orUse ev(6))
  n(0 orUse ev(6))
  n(1 ||| ev(7) ||| ev(8))
  n(0 ||| ev(7) ||| ev(8))
  n(Tools.twoLists(false)(ev(9)))
  n(Tools.twoLists(true) { ev(9) })
  p(generic(false, { p("made"); "x" }, "z"))
  p(generic(true, { p("made"); "x" }, "z"))
  def local(x: => Int, k: Int): Int = if k == 0 then x else local(x, k - 1)
  n(local(ev(10), 3))
  n(Some(1).getOrElse(ev(11)))
  n(None.getOrElse(ev(11)))
  n(Some(1).fold(ev(12))(x => x + 1))
}
@main def main(): Unit = run()
