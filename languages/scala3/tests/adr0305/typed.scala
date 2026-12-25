class Animal(val legs: Int)
class Dog(legs: Int, val name: String) extends Animal(legs)
class Cat extends Animal(4)
trait Shape
case class Circle(r: Int) extends Shape
case class Square(side: Int) extends Shape
class Blob(val size: Int) extends Shape
object Dot extends Shape
trait Run { def run(n: Int): Int }

class Base(message: String) extends RuntimeException(message)
class Low(val code: Int) extends Base("low")
class Bare extends Exception
class Loud(m: String) extends Exception(m) {
  override def getMessage: String = "loud " + super.getMessage
}
case class Boom(n: Int) extends Exception("boom " + n)

object Main {
  def animal(a: Animal): String = a match {
    case d: Dog => "dog " + d.name
    case _: Cat => "cat"
    case other => "animal"
  }
  def shape(s: Shape): Int = s match {
    case c: Circle if c.r > 10 => 100
    case c: Circle => c.r
    case b: Blob => b.size
    case Square(n) => n
    case _ => 0
  }
  def isShape(x: Animal | Shape): Boolean = x match {
    case _: Shape => true
    case _ => false
  }
  def pick(n: Int): Int =
    try {
      if (n == 0) throw new IllegalArgumentException("abc")
      if (n == 1) throw new NoSuchElementException("def")
      if (n == 2) throw new Low(7)
      if (n == 3) throw Boom(8)
      if (n == 4) throw new java.lang.IllegalArgumentException("path")
      n
    } catch {
      case e: NoSuchElementException => 1
      case e: IllegalArgumentException => 2
      case e: Low => e.code
      case b: Boom => b.n
    }
  def first(xs: List[Int]): Int = xs.head
  def rest(xs: List[Int]): List[Int] = xs.tail
  def value(o: Option[Int]): Int = o.get
  def message(n: Int): String =
    try {
      if (n == 0) throw new Low(1)
      if (n == 1) throw new Loud("x")
      if (n == 2) throw Boom(3)
      if (n == 3) first(Nil)
      if (n == 4) value(None)
      if (n == 5) assert(false)
      if (n == 6) require(false)
      if (n == 7) rest(Nil)
      if (n == 8) ???
      "none"
    } catch {
      case e: Base => "base " + e.getMessage
      case e: Exception => e.getMessage()
      case e => "other " + e.getMessage
    }
  def outer(): String =
    try {
      try throw new IllegalArgumentException("inner")
      catch { case e: NoSuchElementException => "wrong" }
    } catch {
      case e: IllegalArgumentException => "outer " + e.getMessage
    }
  def main(args: Array[String]): Unit = {
    println(animal(new Dog(4, "Rex")))
    println(animal(new Cat))
    println(animal(new Cat { val extra = 1 }))
    println(animal(new Animal(2)))
    println(shape(Circle(3)))
    println(shape(Circle(30)))
    println(shape(Square(4)))
    println(shape(new Blob(5)))
    println(shape(Dot))
    println(isShape(Circle(1)))
    println(isShape(Dot))
    println(isShape(new Shape {}))
    println(isShape(new Cat))
    println(pick(0))
    println(pick(1))
    println(pick(2))
    println(pick(3))
    println(pick(4))
    println(pick(5))
    println(message(0))
    println(message(1))
    println(message(2))
    println(message(3))
    println(message(4))
    println(message(5))
    println(message(6))
    println(message(7))
    println(message(8))
    println(message(9))
    println(outer())
    val quiet = new RuntimeException()
    println(quiet.getMessage)
    println("message " + quiet.getMessage)
    println(s"${quiet.getMessage}!")
    println(quiet.getMessage == null)
    println(quiet.getMessage == "null")
    println("null" != quiet.getMessage)
    println(quiet.getMessage == new Exception().getMessage)
    println(new Exception("").getMessage == null)
    println(null != quiet.getMessage)
    try throw new RuntimeException("abc")
    catch { case e: RuntimeException => println(e.getMessage) }
  }
}
