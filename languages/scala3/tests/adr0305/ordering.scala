object Main {
  def sign(a: String, b: String)(using o: Ordering[String]): Int = {
    val c = o.compare(a, b)
    if (c < 0) -1 else if (c > 0) 1 else 0
  }
  def main(args: Array[String]): Unit = {
    println(sign("b", "a"))
    println(sign("a", "ab"))
    println(sign("ab", "a"))
    println(sign("a", "a"))
    println(sign("😀", "｡"))
  }
}
