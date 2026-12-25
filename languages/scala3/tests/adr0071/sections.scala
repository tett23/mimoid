object Main {
  def g(n: Int): Int = n + 1
  def add(a: Int, b: Int): Int = a * 10 + b
  class Box(val k: Int) {
    def plus(n: Int): Int = k + n
    def both(a: Int, b: Int): Int = k + a * b
  }
  def twice(f: Int => Int): Int = f(f(3))
  def two(f: (Int, Int) => Int): Int = f(4, 2)
  def cur(a: Int)(b: Int): Int = a * 100 + b
  def main(args: Array[String]): Unit = {
    val xs = List(4, 5, 6)
    println(List(1, 2).map(g(_)))
    println(List(0, 1).map(xs(_)))
    println(two(add(_, _)))
    println(two(add(_, 3) + _))
    println(twice(add(1, _)))
    val b = new Box(7)
    println(xs.map(b.plus(_)))
    println(xs.map(b.plus(_) + 1))
    println(xs.map(1 + b.plus(_)))
    println(two(b.both(_, _)))
    println(xs.map(z => g(g(1) + z)))
    println(List(List(1, 2), List(3)).map(_.map(g(_))))
    println(xs.map(new Box(_).k))
    println(xs.map(x => List(1, 2).map(add(x, _))))
    println(xs.map(cur(1)(_)))
    println(xs.map(cur(_)(9)))
    val h = add(_: Int, 5)
    println(h(2))
    val f: Int => Int = g(_)
    println(f(9))
    println(xs.filter(List(4, 6).contains(_)))
    println(xs.map(Some(_)))
    println(xs.map(_.toString + "a"))
    println(xs.foldLeft(0)(add(_, _)))
    println(xs.map(if g(1) > 1 then g(_) else g(_)).length)
    val a = Array(10, 20, 30)
    println(List(0, 2).map(a(_)))
    println(List(2, 1).map("abc".charAt(_)))
    println(xs.map(s => s"<${g(s)}>"))
    println(xs map (g(_)))
    println(List("a", "b").map("x" + _))
    println(xs.map(List(_, 1)))
    println(xs.map((_, 1)))
  }
}
