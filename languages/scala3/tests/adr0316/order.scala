case class P(var x: Int, y: Int)
class Grid { val cells: Array[Int] = new Array[Int](4); def update(i: Int, j: Int, v: Int): Unit = { cells(i * 2 + j) = v } }
object Main {
  def id[A](s: String, a: A): A = { println(s); a }
  def main(args: Array[String]): Unit = {
    val p = P(1, 2)
    val g = new Grid
    val a = new Array[Int](2)
    id("receiver", p).x = id("value", 5)
    id("grid", g)(id("i", 1), id("j", 0)) = id("v", 6)
    id("array", a)(id("index", 1)) = id("element", 7)
    id("again", p).x += id("more", 1)
    println(id("copied", p).copy(y = id("y", 8), x = id("x", 9)))
    println(p.x + g.cells(2) + a(1))
  }
}
