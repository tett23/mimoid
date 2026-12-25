object Main {
  def id(n: Int): Int = n
  def t(x: () => Unit): Unit = try { x() } catch { case e: Throwable => println(e) }
  def main(args: Array[String]): Unit = {
    var c = 0
    for i <- 2147483646 to 2147483647 do c += 1
    println(c)
    c = 0
    for i <- 2147483647 to 2147483647 do c += 1
    println(c)
    c = 0
    for i <- 1 to 2147483647 by 1000000000 do c += 1
    println(c)
    c = 0
    for i <- -2147483648 to -2147483647 by 1 do c += 1
    for i <- -2147483647 to -2147483648 by -1 do c += 10
    println(c)
    c = 0
    for i <- 1 until 1 do c += 1
    for i <- 3 to 1 do c += 1
    for i <- 1 to 3 by -1 do c += 1
    println(c)
    val e = 1 to 0
    t(() => println(e.head))
    t(() => println(e.last))
    t(() => println((1 to 3)(5)))
    t(() => println((1 to 3)(-1)))
    t(() => println(Vector(1)(4)))
    t(() => println(Vector(1)(-1)))
    val none = Vector[Int]()
    t(() => println(none.head))
    t(() => println(none.last))
    val no = List[Int]()
    t(() => println(no.last))
    t(() => println(1 to 3 by id(0)))
    t(() => println((Int.MinValue to Int.MaxValue).length))
    t(() => println((Int.MinValue to Int.MaxValue).size))
    println(Int.MinValue to Int.MaxValue)
    println(1 to 3)
    println(1 until 4)
    println(1 to 10 by 3)
    println(1 to 0)
    println(1 to 10 by 4)
    println(1 until 10 by 4)
    println(1 until 9 by 4)
    println(10 to 1 by -3)
    println(1 until 1)
    println((1 to 3).sum)
    println((1 to 0).sum)
    println((1 to 100000).sum)
    val r = 1 to 9 by 2
    println(r.length)
    println(r.size)
    println(r.isEmpty)
    println(r.head)
    println(r.last)
    println(r(2))
    println(r.toList)
    println(r.map(x => x * 1.5))
    println(r.flatMap(x => List(x, -x)))
    println((1 to 3) == List(1, 2, 3))
    println((1 to 3) == Vector(1, 2, 3))
    println(List(1, 2) == Vector(1, 2))
    println(List(1, 2) == Vector(1, 3))
    println((1 to 3) == (1 until 4))
    println((1 to 3) != (1 until 3))
    println((1 to 0) == (5 until 5))
    println((1 to 1 by 5) == (1 to 1))
    println(Vector("a", "b") == Vector("a", "b"))
    println(Some(Vector(1)) == Some(Vector(1)))
    println((Vector(1), 1 to 2))
    println(List(1 to 2, 3 to 4))
    val v = Vector(1, 2, 3)
    println(v.length + v.size + v.head + v.last + v(1))
    println(v.isEmpty)
    println(v.toList)
    println(v.sum)
    println(List(100.toByte, 100.toByte).sum)
    println(List(2000000000, 2000000000).sum)
    println(List(1.5, 2.5).sum)
    println(List(BigInt(3), BigInt(4)).sum)
    println(List(1L, 2L).sum)
    println(no.sum)
    println(List(1, 2, 3).last)
    println(for i <- 1 to 0 yield i)
    println(s"${1 to 2} and ${Vector("x")}")
    var total = 0L
    for i <- 1 to 300000 do total += i
    println(total)
    println((for i <- 1 to 100000 if i % 2 == 0 yield i).length)
    val xs: Vector[String] = for x <- Vector(1, 2) yield "s" + x
    println(xs)
    println(List(BigInt(1)) == List(BigInt(1)))
  }
}
