case class P(var x: Int, y: Int) { var z: Int = 1; def grow(): Unit = { x += 1; z = x } }
class Keep(val p: P)
object Main {
  def write(p: P): Unit = { p.x = 7 }
  def main(args: Array[String]): Unit = {
    val p = P(1, 2)
    val q = p
    val k = new Keep(p)
    val xs = List(p)
    val add = (n: Int) => { p.x = p.x + n }
    q.x = 5; println(p.x)
    write(q); println(k.p.x)
    add(1); add(1); println(xs.head.x)
    k.p.grow(); println(q.x); println(q.z); println(p)
  }
}
