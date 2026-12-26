object Main {
  def ap(f: Int => Any): Any = f(1)
  def d(f: Int => Double): Double = f(1)
  def main(args: Array[String]): Unit = {
    val f: Int => Any = _ + 1
    println(f(2))
    println(ap(_ + 1))
    val g: Int => Double = _ + 1
    println(g(2))
    println(d(_ + 1))
    val h: Any => Boolean = _ == 1
    println(h(1))
    var k: Int => Any = _ * 2
    k = _ * 3
    println(k(2))
    println(List(1, 2).map(_ + 1))
    val l: List[Int => Any] = List(_ + 1, _ => "a")
    println(l.map(_(1)))
  }
}
