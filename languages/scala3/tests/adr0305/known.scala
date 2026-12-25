object Main:
  def f(s: String): Unit = println("a " + s)
  def show(b: Boolean, c: Char): Unit =
    println("b " + b + " " + c)
    println(b)
    println(c)
    println(s"$b $c ${!b}")
    println(b.toString + c.toString)
  def same(a: String, b: String): Unit =
    println(a + "x" == b + "x")
    println(a + "x" != b + "x")
  def main(args: Array[String]): Unit =
    f("xy")
    show(true, 'q')
    show(1 > 2, '\u00E9')
    same("a", "a")
    same("a", "b")
    println('a' == 'a')
    println(true != false)
    println("n" + 1 + 2)
