object Hof:
  def compose(fs: List[Int => Int]): Int => Int = fs match
    case Nil => (x: Int) => x
    case f :: rest =>
      val g = compose(rest)
      (x: Int) => f(g(x))
  def range(a: Int, b: Int): List[Int] = if a > b then Nil else a :: range(a + 1, b)
  def add(a: Int)(b: Int): Int => Int = (c: Int) => (a * 3 + b * 5 + c) % 1009
  def work(k: Int): Int =
    val h = compose(List((x: Int) => x + 1, (x: Int) => x * 2, add(k)(7)))
    range(1, 40).map(h).filter((x: Int) => x % 3 != 0).foldLeft(0)((a: Int, x: Int) => (a * 7 + x) % 1000003)
  def fib(n: Int, k: Int => Int): Int =
    if n < 2 then k(n) else fib(n - 1, (a: Int) => fib(n - 2, (b: Int) => k(a + b)))
  def main(args: Array[String]): Unit =
    var s = 0
    var i = 1
    while i <= 4000 do
      s = (s + work(i)) % 1000003
      i += 1
    println(s)
    println(fib(23, (x: Int) => x))
