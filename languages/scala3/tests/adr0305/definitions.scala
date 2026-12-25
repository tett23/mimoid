trait Shape {
  def area: Double
  def name: String = "shape"
}
class Square(w: Int) extends Shape {
  def area = w * w
}
class Circle(r: Double) extends Shape {
  def area = r * r
  override def name = "circle"
}
trait Order[A] {
  def lt(a: A, b: A): Boolean
}
class Stack[A] {
  private var items: List[A] = Nil
  def push(a: A): Unit = { items = a :: items }
  def top: Option[A] = items.headOption
}
class Cache {
  def get(key: String): Int = key.length
}
implicit class Texts(s: String) {
  def shout: String = s + "!"
  def size2: Int = s.length * 2
}
object Names {
  type Id = Int
  type Pair[A] = (A, A)
  def next(i: Id): Id = i + 1
  def swap[A](p: Pair[A]): Pair[A] = (p._2, p._1)
}
object Main {
  def least[A](a: A, b: A)(o: Order[A]): A = if (o.lt(a, b)) a else b
  def compare[A](a: A, b: A)(using Ordering[A]): Int = summon[Ordering[A]].compare(a, b)
  def both(n: Int & Int): Int = n + 1
  def main(args: Array[String]): Unit = {
    // A method without a written type has that of the one that it overrides.
    val shapes: List[Shape] = List(new Square(2), new Circle(1.5))
    shapes.foreach(s => println(s.name + " " + s.area))
    println(shapes.map(_.area).foldLeft(0.0)(_ + _))
    // A function where an instance with one method is needed.
    println(least(3, 2)((a, b) => a < b))
    println(least("b", "a")(_ < _) + "c")
    // `A(…)` instead of `new A(…)`.
    val stack = Stack[Double]()
    stack.push(1)
    println(stack.top)
    println(Cache().get("abc") + 1)
    // The methods of an implicit class, a type alias, `summon` and an intersection.
    println("a".shout)
    println("abc".size2 + 1)
    println(Names.next(3) + 1)
    println(Names.swap((1, 2))._1 + 1)
    println(compare(1, 2) + 1)
    println(both(2))
  }
}
