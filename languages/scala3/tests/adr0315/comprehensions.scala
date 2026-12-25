class Box(val x: Int) {
  def map(f: Int => Int): Box = new Box(f(x))
}
class Counter { var n = 4 }
object Main {
  def p(i: Int): Boolean = { println("p" + i + " "); i != 2 }
  def f(i: Int): Int = { println("f" + i + " "); i * 10 }
  def d(i: Int): Unit = println("d" + i + " ")
  def main(args: Array[String]): Unit = {
    var s = 0
    for i <- 1 to 3 do s += i
    println(s)
    s = 0
    for i <- 10 to 1 by -3 do s = s * 100 + i
    println(s)
    s = 0
    for i <- 1 to 3; j <- i to 3 if (i + j) % 2 == 0; k = i * 10 + j do s = s * 100 + k
    println(s)
    println(for case Some(x) <- List(Some(1), None, Some(3)) yield x)
    println(for (a, b) <- List((1, 2), (3, 4)) yield a * b)
    println(for i <- 1 to 3 yield i)
    println(for x <- List(1, 2); y <- 1 to x yield x * 10 + y)
    println(for x <- 1 to 2; y <- List(5, 6) yield x * 10 + y)
    println(for x <- List(1, 2, 3); y <- (if x == 2 then None else Some(x)) yield y)
    val one: Option[Int] = Some(1)
    println(for x <- one if x > 1 yield x)
    println(for i <- List(1, 2, 3) if p(i) yield f(i))
    for i <- 1 to 2; k = f(i) do d(k)
    println()
    println((for x <- new Box(3) yield x * 5).x)
    for x <- List(4, 5) do println(x)
    for (x <- List(4, 5)) println(x + 1)
    for {
      x <- List("a", "b")
      c <- List(x + "1", x + "2")
      n = x.length
      if n > 0
    } println(x + c + n)
    val names = for {
      (name, age) <- List(("ann", 30), ("bob", 20), ("cid", 40))
      if age > 25
      upper = name + "!"
      (l, r) = (age / 10, age % 10)
    } yield s"$upper $l $r"
    println(names)
    val a = Array(1, 2, 3)
    var t = 0
    for x <- a if x != 2 do t = t * 10 + x
    println(t)
    for i <- 0 until a.length do a(i) *= 2
    for x <- a do println(s"$x ")
    println()
    for c <- "aé😀" do println(s"${c.toInt} ")
    println()
    for c <- "abc" if c != 'b' do println(c)
    println()
    val c = new Counter
    c.n += 1
    println(c.n)
    var x = 7
    x %= 4
    println(x)
    a(0) += 1
    println(a(0))
    println(5 max 7)
    println(6 min 2)
    println(5.max(7))
    println(List(1, 2, 3) map (x => x + 1))
    println(List(1, 2, 3) map (_ * 2) filter (_ > 2))
    List(1, 2) foreach (x => println(x))
    val e: Either[String, Int] = Right(3)
    for x <- e do println(x)
    println(for x <- e yield x + 1)
    for i <- 1 to 2 do
      for j <- 1 to 2 do
        println(i * j)
        println(",")
    println()
    val fs = for i <- 1 to 3 yield (y: Int) => i * y
    println(fs(2)(10))
    println(for x <- Vector(1.5, 2.5) yield x * 2)
    println(for i <- 1 to 5 if i % 2 == 1 yield i.toString)
    println(for i <- 1 to 5 if i % 2 == 1; j <- i to 5 if j > 3 yield (i, j))
    for i <- 1 to 3 do { val k = i * i; println(k) }
    for _ <- 1 to 2 do println("x")
    println()
    println((for x: Int <- List(1, 2) yield x).sum)
    println((for w @ (u, v) <- List((1, "a"), (2, "b")) yield v + w).length)
    println(for a <- 1 to 2; b = a + 1; c = b * 2; if c > 4; d = c yield (a, b, c, d))
  }
}
