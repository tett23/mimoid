case class P(var x: Int, y: Int) { var z: Int = x * 10 }
object Main {
  def main(args: Array[String]): Unit = {
    val p = P(1, 2)
    val q = p.copy(y = 3)
    q.x = 5
    println(p.x); println(q)
    p.x = 9; p.z = 0
    val r = p.copy()
    println(q.x); println(r.z); println(p == r); println(p == q)
  }
}
