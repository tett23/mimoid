object Main {
  def early(x: Int): Int = { if (x > 3) return 100; x + 1 }
  def loop(n: Int): Int = {
    var i = 0
    while (i < 10) { i += 1; if (i > n) return i * 100 }
    -1
  }
  def matched(o: Option[Int]): Int = {
    val v = o match { case Some(x) => x; case None => return 7 }
    v * 2
  }
  def tried(x: Int): Int = {
    try { if (x > 0) return 1; println("t") } finally { println("f") }
    3
  }
  def unit(x: Int): Unit = { if (x > 0) return; println("u") }
  def operand(x: Int): Int = 1 + (if (x > 0) return 5 else 2)
  def finallyRuns(x: Int): Int = try { return x } finally { println("g") }
  def nonLocal(xs: List[Int]): Int = {
    try { xs.foreach(x => if (x > 1) return x) } catch { case e: Exception => println("caught") }
    0
  }
  def caught(xs: List[Int]): Int = {
    val r = try { xs.foreach(x => if (x > 1) return x); 0 } catch { case _: Throwable => -5 }
    r * 2
  }
  def cancelled(): Int = {
    val r = try { try { return 1 } finally { throw new RuntimeException("z") } } catch { case _: RuntimeException => 2 }
    r * 10
  }
  def condition(): Int = {
    var i = 0
    while ({ i += 1; if (i > 3) return i * 7; true }) {}
    0
  }
  def outer(depth: Int, f: Int => Unit): Int = {
    if (depth == 0) { f(0); println("not here"); return -1 }
    val r = if (depth == 2) outer(1, x => return 42 + x) else outer(0, f)
    println("back " + depth)
    r + 1
  }
  def nested(n: Int): Int = {
    def inner(k: Int): Int = { if (k > n) return k * 10; k }
    val a = inner(1)
    if (a > 5) return a
    a + inner(n + 1)
  }
  def deep(n: Int): Int = {
    var i = 0
    while (i < 5) {
      var j = 0
      while (j < 5) {
        try { if (i * j == n) return i * 10 + j } catch { case e: IllegalArgumentException => println("no") }
        j += 1
      }
      i += 1
    }
    -1
  }
  def fromCatch(x: Int): String = {
    try { if (x > 0) throw new IllegalArgumentException("a") }
    catch { case e: IllegalArgumentException => return "from " + e.getMessage }
    "end"
  }
  def wide(x: Int): Double = { if (x > 0) return 1; 2.5 }
  def count(n: Int, acc: Int): Int = { if (n == 0) return acc; return count(n - 1, acc + 1) }
  def order(x: Int): Int = {
    def say(s: String, n: Int): Int = { println(s); n }
    say("a", 1) + say("b", if (x > 0) return 9 else 2) + say("c", 3)
  }
  def pair(p: (Int, Int)): Int = {
    val (a, b) = p
    val f = (n: Int) => n + a
    if (a > b) return f(1)
    List(a, b).map(x => f(x)).foldLeft(0)((s, x) => s + x)
  }
  def main(args: Array[String]): Unit = {
    println(early(5)); println(early(1))
    println(loop(3)); println(loop(20))
    println(matched(None)); println(matched(Some(4)))
    println(tried(1)); println(tried(0))
    unit(1); unit(0)
    println(operand(1)); println(operand(0))
    println(finallyRuns(8))
    println(nonLocal(List(1, 2))); println(nonLocal(List(1)))
    println(caught(List(1, 2)))
    println(cancelled())
    println(condition())
    println(outer(2, x => ()))
    println(nested(3)); println(nested(0))
    println(deep(6)); println(deep(7))
    println(fromCatch(1)); println(fromCatch(0))
    println(wide(1)); println(wide(0))
    println(count(1000000, 0))
    println(order(1)); println(order(0))
    println(pair((3, 1))); println(pair((1, 3)))
  }
}
