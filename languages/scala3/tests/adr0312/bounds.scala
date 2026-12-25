object Main {
  def id[A](x: A): A = x
  def fails(body: () => Unit): Unit =
    try { body(); println("no failure") } catch {
      case e: ArrayIndexOutOfBoundsException => println("array " + e.getMessage)
      case e: StringIndexOutOfBoundsException => println("string " + e.getMessage)
      case e: IndexOutOfBoundsException => println("other " + e.getMessage)
    }
  def value(): Int = { println("value"); 9 }
  def main(args: Array[String]): Unit = {
    val a = Array(1, 2)
    println(a(1))
    println(a.length)
    fails(() => println(Array(1, 2)(5)))
    fails(() => println(a(-1)))
    fails(() => println(a(2)))
    fails(() => { a(2) = value() })
    a(1) = 7
    println(a(1))
    fails(() => { a(5) += 1 })
    a(0) += 5
    println(a(0))
    val d = Array(1.5, 2.5)
    println(d(1))
    d(0) = 4
    println(d(0))
    val t = Array("x", "y")
    println(t(1))
    fails(() => println((new Array[Int](3))(3)))
    val s = "abc"
    println(s.charAt(2))
    fails(() => println(s.charAt(3)))
    fails(() => println(s.charAt(-1)))
    println(s.substring(1))
    println(s.substring(1, 2))
    println(s.substring(3) + "|")
    fails(() => println(s.substring(4)))
    fails(() => println(s.substring(2, 1)))
    fails(() => println(s.substring(0, 9)))
    fails(() => println(s.substring(-1, 2)))
    val l = List(1, 2, 3)
    println(l(0))
    println(l(2))
    fails(() => println(l(3)))
    fails(() => println(l(-1)))
    val e = List[Int]()
    fails(() => println(e(0)))
    println(List("p", "q")(1))
  }
}
