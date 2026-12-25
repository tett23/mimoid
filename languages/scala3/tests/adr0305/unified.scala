class Box[A](val value: A) {
  def map[B](f: A => B): Box[B] = new Box(f(value))
  def same(other: Box[A]) = other.value
}
object Main {
  def either(b: Boolean) = if b then 1 else "one"
  def loop(n: Int): List[Int] = if n == 0 then Nil else n :: loop(n - 1)
  def even(n: Int): Boolean = if n == 0 then true else odd(n - 1)
  def odd(n: Int) = if n == 0 then false else even(n - 1)
  def second[A, B](p: (A, B)): B = p._2
  def twice[A](f: A => A, x: A): A = f(f(x))
  def main(args: Array[String]): Unit = {
    println(List(1, "a", 2.5).length)
    either(true) match {
      case _ => println("matched")
    }
    val nested = List(List(1), List("x"))
    println(nested.map(xs => xs.length))
    println(new Box(2).map(n => n + 0.5).value)
    println(new Box("b").same(new Box("c")) + "!")
    println(loop(3))
    println(even(4))
    println(second((1, "two")) + second(("a", 1.5)))
    println(twice((n: Int) => n * 100000, 7))
    val f: Int => Any = n => n
    f(1)
    val opt = if args.length > 100 then None else Some("s")
    println(opt.map(s => s.length + 1).getOrElse(0))
    println(opt.getOrElse(3) == 3)
  }
}
