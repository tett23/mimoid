class Box(val n: Int) {
  def find(xs: List[Int]): Int = {
    xs.foreach { x => if (x == n) return x * 100 }
    n
  }
  def loop(): String = {
    var i = 0
    while (true) { i += 1; if (i == n) return "at " + i }
    "never"
  }
}
object Main {
  def runtime(xs: List[Int]): Int = {
    try { xs.foreach(x => if (x > 1) return x) } catch { case e: RuntimeException => println("caught") }
    0
  }
  def lazily(x: Int): Int = {
    lazy val v: Int = if (x > 0) return 11 else 4
    println("before")
    v + 1
  }
  def closureLoop(xs: List[Int]): Int = {
    val f = (x: Int) => {
      var i = 0
      while (i < x) {
        i += 1
        try { if (i == 3) return i * 1000 } finally { println("i" + i) }
      }
      i
    }
    println(f(2)); println(f(5))
    0
  }
  def tuple(x: Int): (Int, String) = { if (x > 0) return (x, "p"); (0, "z") }
  def whole(x: Int): Double = { var i = 0; while (i < 3) { i += 1; if (i == x) return i }; 0.5 }
  def rethrow(x: Int): Int = {
    try {
      try { if (x == 0) throw new RuntimeException("q"); return x } finally { println("in") }
    } catch { case e: RuntimeException => println("c " + e.getMessage); return -1 } finally { println("out") }
  }
  def matches(x: String): String = x match {
    case s if s == "a" => return "A"
    case _ => "other"
  }
  def caughtInLoop(xs: List[Int]): Int = {
    var i = 0
    var hits = 0
    while (i < 3) {
      i += 1
      try { xs.foreach(x => if (x > 1) return x) } catch { case _: Throwable => hits += 1 }
    }
    hits
  }
  def localClosure(n: Int): Int = {
    def go(k: Int): Int = {
      List(1, 2, 3).foreach(x => if (x == k) return x * 10)
      if (n > 5) return n
      -k
    }
    go(2) + go(7)
  }
  var saved: Int => Int = x => x
  def save(): Int = { saved = x => return x; 1 }
  def layout(x: Int): Int = {
    if (x == 1) return
      10
    if (x == 2)
      return 20
    if (x == 3) {
      return 30
    }
    40
  }
  def nothing(x: Int): Unit = {
    if (x == 1) {
      return
    }
    if (x == 2) return
    println("nothing " + x)
  }
  def main(args: Array[String]): Unit = {
    val b = new Box(3)
    println(b.find(List(1, 3))); println(b.find(List(1))); println(b.loop())
    println(runtime(List(1, 2)))
    println(lazily(1)); println(lazily(0))
    println(closureLoop(Nil))
    println(tuple(1)); println(tuple(0))
    println(whole(2)); println(whole(9))
    println(rethrow(5)); println(rethrow(0))
    println(matches("a")); println(matches("b"))
    println(caughtInLoop(List(1, 2)))
    println(localClosure(1)); println(localClosure(6))
    println(layout(1)); println(layout(2)); println(layout(3)); println(layout(4))
    nothing(1); nothing(2); nothing(3)
    println(save())
    if (b.n == 3) return
    println("not printed")
  }
}
