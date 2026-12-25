@main def main(): Unit = {
  val b = true
  val s: String = "s"
  val p = List(if b then 1 else 2.0)
  println(p)
  println(s"${if b then 1 else 2.0}")
  println((if b then 1 else 2.0) == 1)
  val q = (if b then 1 else 2.0, 1)
  println(q)
  def id[A](x: A): A = x
  println(id(if b then 1 else 2.0))
  val u = -(1)
  val v = if b then (1) else 2.0
  println(v)
  val w = if b then -1 else 2.0
  println(w)
  val k = if b then 1 + 1 else 2.0
  println(k)
  val r = if b then { 1 } else { 2.0 }
  println(r)
  val h = if b then 1 else if b then "a" else 2.0
  println(h)
  val g: Int | Double = if b then 1 else 2.0
  println(g)
}
