class Box(val x: Int, val log: String) {
  def map(f: Int => Int): Box = { println("map"); new Box(f(x), log) }
  def withFilter(p: Int => Boolean): Box = { println("filter " + p(x)); this }
  def foreach(f: Int => Unit): Unit = f(x)
}
class Pair(val x: Int) {
  def map(f: ((Int, Int)) => Int): Pair = { println("map"); new Pair(f((x, x))) }
  def withFilter(p: ((Int, Int)) => Boolean): Pair = { println("filter " + p((x, x))); this }
}
object Main {
  def main(args: Array[String]): Unit = {
    val b = new Box(3, "")
    println("var"); for x <- b yield x
    println("typed"); for x: Int <- b yield x
    println("wild"); for _ <- b yield 1
    println("caseVar"); for case x <- b yield x
    println("lit"); for case 3 <- b yield 1
    val p = new Pair(4)
    println("tuple"); for (a, b) <- p yield a + b
    println("tuple1"); for (a, _) <- p yield a
    println("casetuple"); for case (a, b) <- p yield a
    println("tupleTyped"); for (a: Int, b) <- p yield a
    println("bind"); for q @ (a, b) <- p yield a
    println(for (a, b) <- List((1, 2), (3, 4)) yield a * b)
    println(for Some(x) <- List(Some(1), Some(3)) yield x)
  }
}
