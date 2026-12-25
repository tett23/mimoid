class B(val f: () => Int, val g: Int => Int) { def h: Int => Int = x => x + 1; def m(): Int = f() + g(1) }
object Main {
  def counter(): () => Int = { var n = 0; () => { n += 1; n } }
  def main(args: Array[String]): Unit = {
    val k = counter(); println(k()); println(k())
    println(counter()())
    val fs = List(() => 1, () => 2)
    println(fs.head())
    val b = new B(() => 7, x => x * 3)
    println(b.f()); println(b.g(4)); println(b.h(5)); println(b.m())
  }
}
