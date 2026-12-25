object Counter {
  var total = 0
  val step = 3
  lazy val late = { println("late"); step * 2 }
  val names = List("a", "b")
  def add(x: Int): Int = { total += x; total }
  def show: String = s"total $total"
}
object Main {
  var n = 1
  val k = 10
  val table = List((1, "one"), (2, "two"))
  def h(x: Int): Int = x + k
  def app(f: Int => Int): Int = f(1)
  def twice(f: () => Unit): Unit = { f(); f() }
  def main(args: Array[String]): Unit = {
    println(List(1, 2).map(x => x + k))
    List(1, 2, 3).foreach(x => n += x)
    println(n)
    val f = () => n * 2
    n = 5
    println(f())
    println(List(1, 2).map(h))
    println(app(h) + h(2))
    println(app(Counter.add))
    println(List(1, 2, 3).map(Counter.add))
    println(List(1, 2, 3).map(x => Counter.add(x) * Counter.step))
    println(Counter.show)
    println(List(1).map(x => x + Counter.late) == List(7))
    println(List(1).map(_ + Counter.late))
    twice(() => println(s"n = $n"))
    twice(() => { n += 1; Counter.total -= 1 })
    println(s"$n ${Counter.total}")
    println(table.map((i, s) => s"$i$s$k"))
    println(List(3, 4).foldLeft(0)((a, x) => a * k + x))
    val g = h
    println(g(1))
    println((if n > 3 then h else Counter.add)(1))
    for i <- 1 to 3 do n += i * k
    println(n)
    println(try app(x => if x == 1 then throw new RuntimeException("x" + k) else n).toString catch { case e: RuntimeException => e.getMessage + n })
    println(Counter.names.map(s => s + k).length + { val z = n; z })
    var i = 0
    while (i < 100000) { List(1).foreach(x => n += x); i += 1 }
    println(n)
  }
}
