def ev(k: Int): Int = { println("ev"); k }
def p(s: String): Unit = println(s)
def n(k: Int): Unit = println(k)
def inner(x: => Int): Int = { p("inner"); x }
def outer(x: => Int): Int = { p("outer"); inner({ p("arg"); x }) }
def drop(x: => Int): Int = { p("drop"); 0 }
def run(): Unit = {
  n(outer(ev(1)))
  n(drop(outer(ev(2))))
  n(inner(drop(inner(ev(3)))))
}
@main def main(): Unit = run()
