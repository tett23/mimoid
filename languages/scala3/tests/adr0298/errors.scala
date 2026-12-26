def ev(k: Int): Int = { println("ev"); k }
def p(s: String): Unit = println(s)
def n(k: Int): Unit = println(k)
def guarded(x: => Int): Int = try x catch case e: RuntimeException => { p(e.getMessage); -1 }
def later(x: => Int): Int = { p("in"); x }
def run(): Unit = {
  n(guarded(ev(1)))
  n(guarded({ ev(1); throw new RuntimeException("bad") }))
  try n(later(throw new RuntimeException("later")))
  catch case e: RuntimeException => p(e.getMessage)
}
@main def main(): Unit = run()
