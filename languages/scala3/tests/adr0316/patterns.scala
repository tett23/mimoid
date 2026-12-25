case class P(var x: Int, y: Int)
object Main {
  def main(args: Array[String]): Unit = {
    val p = P(1, 2)
    println(p match { case P(a, _) => p.x = 9; a })
    val P(b, c) = p
    p.x = 3
    println(b + c)
    p match { case q @ P(3, d) => q.x = 4; println(p.x + d); case _ => println("no") }
  }
}
