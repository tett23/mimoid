class Box[A](val value: A) {
  def text: String = "Box(" + value + ")"
  def has(x: A): Boolean = value == x
  def pairWith[B](b: B): String = text + b
  def any: Any = value
  val first: String = "first " + value
  def map[B](f: A => B): Box[B] = new Box(f(value))
}
class Named[A](v: A, val name: String) extends Box[A](v) {
  override def text: String = name + "=" + v
}
class Ints(n: Int) extends Box[Int](n) { def next: String = (value + 1).toString }
class Pairs[A, B](a: A, b: B) extends Box[(A, B)]((a, b))
trait Shower { def show[T](x: T): String }
class Angle extends Shower { def show[T](x: T): String = "<" + x + ">" }
class Fixed extends Shower { def show[T](x: T): String = "fixed" }
trait Holder[A] { def get: A; def describe: String = "holds " + get }
class Str(s: String) extends Holder[String] { def get: String = s }
object One extends Holder[Double] { def get: Double = 1.0 }
case class Wrap[A](a: A) {
  def show: String = "wrapped " + a
  def both[B](b: B): String = "" + a + b
}
case class Loud[A](a: A) { override def toString: String = "Loud " + a }
enum Tree[A] {
  case Leaf(a: A)
  case Node(l: Tree[A], r: Tree[A])
  def text: String = this match { case Leaf(a) => "" + a; case Node(l, r) => "(" + l.text + " " + r.text + ")" }
}
class Stack[A] {
  private var items: List[A] = Nil
  def push(x: A): Unit = { items = x :: items }
  def has(x: A): Boolean = items.contains(x)
  override def toString: String = "Stack" + items
}
def holder[A](x: A): Holder[A] = new Holder[A] { def get: A = x; override def describe: String = "anon " + x }
def plain[A](x: A): Holder[A] = new Holder[A] { def get: A = x }
def use[A](s: Shower, x: A): String = s.show(x)
extension [A](x: A) { def shown: String = "ext " + x; def eqTo(y: A): Boolean = x == y }
object Main {
  def main(args: Array[String]): Unit = {
    val b = new Box("b")
    println(b.text); println(b.has("b" + "")); println(b.pairWith(1.5)); println(b.any); println(b.first)
    println(b.map(s => s.length + 0.5).text)
    val n: Box[Int] = new Named(3, "n"); println(n.text); println(n.has(3)); println(n.first)
    println(new Ints(4).text); println(new Ints(4).next); println(new Pairs(1, "p").text)
    println(new Angle().show("x")); println(new Angle().show(1.5)); println(new Fixed().show(1))
    println(use(new Angle, 'c')); println(use(new Fixed, 'c'))
    println(new Str("s").describe); println(One.describe); println(holder("h").describe); println(plain(2.5).describe)
    println(Wrap("w").show); println(Wrap(1.5).both('c')); println(Loud("l")); println(List(Loud(2.5))); println(Loud(Loud(1)))
    println(Tree.Node(Tree.Leaf("a"), Tree.Leaf("b")).text)
    val s = new Stack[String]; s.push("q"); println(s.has("q" + "")); println(s); println(s.has("r"))
    println("e".shown); println(2.5.shown); println("a".eqTo("a" + ""))
  }
}
