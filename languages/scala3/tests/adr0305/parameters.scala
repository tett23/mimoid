object Main {
  def app(f: ((Int, Int)) => Int): Int = f((3, 4))
  def main(args: Array[String]): Unit = {
    println(List((1, 2), (3, 4)).map((a, b) => a + b))
    List((1, "x")).foreach((k, v) => println(s"$k $v"))
    println(app((a, b) => a * b))
    println(app(_ + _))
    println(List((1, 2), (3, 4)).map(_ * _))
    println(List((1, 2, 3)).map((a, b, c) => a * b + c))
    More.run()
  }
}
object More {
  def run(): Unit = {
    println(List((1, 2)).map { (a, b) => a - b })
    println(List((1, 2), (3, 4)).map((a: Int, b: Int) => a + b))
    println(List(1, 2, 3).foldLeft(0) { case (a, b) => a * 10 + b })
    println(List((1, 2)).filter((a, b) => a < b))
    println(List((1, 2), (4, 3)).filter(_ < _))
    println(List(1.5, 2.5).foldLeft(1.0)(_ * _))
    val f: ((Int, String)) => String = (n, s) => s + n
    println(f((1, "a")))
    println(List(((1, 2), 3)).map((p, c) => p._1 + p._2 + c))
    println(List((1, 2)).map { case (a, b) => a + b })
    val k: Int => Int => Int = { case x => y => x * 10 + y }
    println(k(3)(4))
  }
}
