object O { final val N = 1 }
@main def main(): Unit = {
  val b = true

  val n = 1
  val a = if b then ((1)) else 2.0
  println(a)
  val c = if b then { println("x"); 1 } else 2.0
  println(c)
  val d = if b then 1 << 2 else 2.0
  println(d)
  val e = if b then ~1 else 2.0
  println(e)
  val f = if b then O.N else 2.0
  println(f)
  val g = if b then 7 / 2 * 3 - 1 else 2.0
  println(g)
  val h = if b then 'a'.toInt else 2.0
  println(h)
  val i = if b then (if b then 1 else 2) else 2.0
  println(i)
  val j = if b then 5 max 3 else 2.0
  println(j)
  val k = if b then -(1) else 2.0
  println(k)
  val l = List(1 + 1, 2.0)
  println(l)
  val m = List((1), n, 2.0)
  println(m)
}
