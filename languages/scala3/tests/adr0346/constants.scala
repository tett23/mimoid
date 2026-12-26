object O { final val N = 1 }
object Main {
  def id[A](x: A): A = x
  def main(args: Array[String]): Unit = {
    val b = true
    val n = 1
    val a1 = if b then 1 else 2.0
    println(a1)
    val a2 = 1 match { case 1 => 1; case _ => 2.0 }
    println(a2)
    val a3 = try 1 catch { case e: Exception => 2.0 }
    println(a3)
    println(List(1, 2.0))
    val a4 = if b then 1 else if b then 2.0f else 3.0
    println(a4)
    val a5 = if b then 1 else if b then "a" else 2.0
    println(a5)
    val a6 = if b then (if b then 1 else 2) else 2.0
    println(a6)
    val c1 = if b then (1) else 2.0
    println(c1)
    val c2 = if b then { println("x"); 1 } else 2.0
    println(c2)
    val c3 = if b then 1 + 1 else 2.0
    println(c3)
    val c4 = if b then 1 << 2 else 2.0
    println(c4)
    val c5 = if b then ~1 else 2.0
    println(c5)
    val c6 = if b then -(1) else 2.0
    println(c6)
    val c7 = if b then 'a'.toInt else 2.0
    println(c7)
    val c8 = if b then O.N else 2.0
    println(c8)
    val c9 = if b then n else 2.0
    println(c9)
    val c10 = if b then 5 max 3 else 2.0
    println(c10)
    println(List((1), n, 2.0))
    println(if b then 1 else 2.0)
    println(s"${if b then 1 else 2.0}")
    val y: Any = if b then 1 else 2.0
    println(y)
    val g: Int | Double = if b then 1 else 2.0
    println(g)
    println(id(if b then 1 else 2.0))
    println(List(if b then 1 else 2.0))
    println(List(1))
    val arr = Array(1, 2.0)
    println(arr(0))
    val v = Vector(1, 2.0)
    println(v(0))
    val l = if b then 1 else 2L
    println(l)
    val f = if b then 1 else 2.0f
    println(f)
  }
}
