object Main {
  def id[A](x: A): A = x
  def fails(body: () => Unit): Unit =
    try { body(); println("no failure") } catch { case e: ArithmeticException => println(e.getMessage) }
  def main(args: Array[String]): Unit = {
    println(200.toByte.toInt)
    println(300.0.toByte)
    println(3e10.toInt)
    println(3e10.toShort)
    println(3e10.toByte)
    println(-3e10.toInt)
    println(1e30.toLong)
    println((-1e30).toLong)
    println((0.0 / 0.0).toInt)
    println((0.0 / 0.0).toLong)
    println((-1.5).toInt)
    println(70000.toShort)
    println(3000000000L.toInt)
    println(5000000000L.toShort)
    println((-1).toChar.toInt)
    println(65.6.toChar)
    println(97.toChar)
    val b: Byte = 127
    val b2 = (b + 1).toByte
    println(b2)
    println(b + 1)
    val s: Short = 32767
    println((s + 1).toShort)
    println(Int.MinValue / -1)
    println(Int.MinValue % -1)
    println(-1 >>> 1)
    println(-1L >>> 1)
    println(Int.MaxValue + 1)
    println(Long.MaxValue + 1)
    val min = Long.MinValue
    println(min / id(-1L))
    println(min % id(-1L))
    println(Byte.MaxValue)
    println(Short.MinValue)
    println(Char.MaxValue.toInt)
    println(Double.MaxValue)
    println(Double.PositiveInfinity)
    println(-7 / 2)
    println(-7 % 2)
    println(7 / id(-2))
    println('a'.toInt + 'b')
    println('a'.toLong)
    println(5.toByte.toDouble)
    fails(() => println(7 / id(0)))
    fails(() => println(7 % id(0)))
    fails(() => println(7L / id(0L)))
    fails(() => println(7L % id(0)))
    fails(() => { val unused = 7 / id(0); println(unused) })
    fails(() => println(7 / 0))
    println(7.0 / 0)
    println(7.0 / 0.0)
    var x = 10
    x /= 3
    println(x)
    x %= 2
    println(x)
    fails(() => { x /= id(0) })
    println(x)
    println(1 << 33)
    println(1L << 33)
    println(1000000 * 1000000)
  }
}
