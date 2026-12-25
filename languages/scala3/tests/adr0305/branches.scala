def b: Boolean = List(1).length > 0
def k: Int = List(1).length
@main def main(): Unit = {
  val x = if b then 1 else 2.0; println(x)
  val y = if b then 1 else 2L; println(y)
  val m = k match { case 1 => 1; case _ => 2.5 }; println(m)
  val i = 1
  val j = if b then i else 2.0; println(j)
  println(if b then 1 else 2.0)
  val t = try 1 catch { case e: Exception => 2.0 }; println(t)
  println(List(1, 2.5)); println(List(i, 2.5)); println(List(1, 2L)); println(List(65, 'a')); println(List(i, 1, 2.5)); println(List(i, 1, 'c'))
  println(List(1, 2.5, 'c')); println(List(1, 2.5f, 2.5))
  val z = if b then 65 else 'a'; println(z)
  val s = if b then 1 else if k == 2 then 2.0 else 3.0; println(s)
}
