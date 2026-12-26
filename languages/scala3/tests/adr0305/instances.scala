package a.b
trait Comb { def comb(a: Int, b: Int): Int; def twice(a: Int): Int = comb(a, a) }
trait Order[A] { def lt(a: A, b: A): Boolean }
abstract class Show { def show(x: Double): String }
class Holder(val c: Comb) { var d: Comb = _ + _ }
object Main {
  val top: Comb = (x, y) => x * y
  def pick(b: Boolean): Comb = if (b) (x, y) => x + y else (x, y) => x - y
  def sub(x: Int, y: Int): Int = x - y
  def use(c: Comb): Int = c.comb(10, 3)
  def main(args: Array[String]): Unit = {
    val f: Comb = (x, y) => x - y
    println(f.comb(3, 1))
    println(f.twice(4))
    val g: Comb = _ + _
    println(g.comb(3, 1) + top.comb(3, 4))
    println(pick(true).comb(1, 2))
    println(pick(false).comb(1, 2))
    val o: Order[String] = (a, b) => a < b
    println(o.lt("a", "b"))
    val s: Show = x => "<" + x + ">"
    println(s.show(1))
    val m: Comb = { case (x, y) => x * y }
    println(m.comb(5, 6))
    var h = new Holder((x, y) => x)
    h.d = (x, y) => y
    println(h.c.comb(7, 8) + h.d.comb(7, 9))
    val k = 100
    val cap: Comb = (x, y) => { val z = x + k; z + y }
    println(cap.comb(1, 2))
    println(use((x, y) => x * y))
    println(use(_ - _))
    val e: Comb = sub
    println(e.comb(9, 4))
    def local(c: Comb): Int = c.comb(1, 1)
    println(local((x, y) => x + y))
    val list: List[Comb] = List((x, y) => x, _ + _)
    println(list.map(_.comb(2, 3)))
    val opt: Option[Comb] = Some((x, y) => x)
    println(opt.map(_.comb(2, 3)))
  }
}
