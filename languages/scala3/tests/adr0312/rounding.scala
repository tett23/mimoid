object Main {
  def r(x: Double): Unit = println(math.round(x))
  def main(args: Array[String]): Unit = {
    r(-2.5); r(2.5); r(-2.6); r(-2.4); r(2.4); r(-0.5); r(0.5); r(-0.0); r(1.5); r(-1.5)
    r(0.49999999999999994); r(-0.49999999999999994); r(4503599627370497.0); r(-4503599627370497.0)
    r(9007199254740991.0); r(4503599627370495.5); r(-4503599627370495.5); r(1e30); r(-1e30)
    r(0.0 / 0.0); r(1.0 / 0.0); r(-1.0 / 0.0); r(9.223372036854775e18); r(3e10)
    println(scala.math.round(-3.5));
    val n: Long = math.round(2.7); println(n + 1)
    println(math.round(2.5).toInt * 2)
  }
}
