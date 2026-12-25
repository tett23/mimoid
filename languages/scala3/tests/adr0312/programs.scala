import scala.math.BigInt
import scala.util.control.Breaks

class Account(var total: BigInt) {
  def add(n: Int): Unit = total += n
}
class Buffer(val items: Array[Int]) {
  def at(i: Int): Int = items(i)
  def put(i: Int, v: Int): Unit = items(i) = v
}
object Main {
  def name(e: Throwable): String = e match {
    case _: ArrayIndexOutOfBoundsException => "array"
    case _: StringIndexOutOfBoundsException => "string"
    case _: IndexOutOfBoundsException => "index"
    case _: NumberFormatException => "format"
    case _: IllegalArgumentException => "argument"
    case _: ArithmeticException => "arithmetic"
    case _ => "other"
  }
  def fails(body: () => Unit): Unit =
    try { body(); println("no failure") } catch { case e: Throwable => println(name(e)) }
  def average(xs: List[Int], n: Int): Int = xs.foldLeft(0)((a, x) => a + x) / n
  def fibonacci(n: Int, a: BigInt, b: BigInt): BigInt = if n == 0 then a else fibonacci(n - 1, b, a + b)
  def main(args: Array[String]): Unit = {
    val account = new Account(1)
    account.add(5)
    println(account.total)
    val b = new Buffer(new Array[Int](2))
    b.put(1, 4)
    println(b.at(1))
    fails(() => println(b.at(2)))
    fails(() => b.put(-1, 0))
    fails(() => println("abc".charAt(5)))
    fails(() => println(List(1)(4)))
    fails(() => println("q".toInt))
    fails(() => println(average(List(1, 2), 0)))
    println(average(List(1, 2, 6), 3))
    println(fibonacci(300, 0, 1))
    try { println("q".toLong) } catch { case e: IllegalArgumentException => println(e) }
    try { println(1 / (b.at(1) - 4)) } catch { case e: java.lang.ArithmeticException => println(e) }
    try { throw new ArithmeticException("mine") } catch { case e: RuntimeException => println(e) }
    val n: Byte = "12".toByte
    val m = n * 20
    println(m)
    println(m.toByte)
    var i: Byte = 100
    i = (i + 100).toByte
    println(i)
    val c = 'x'
    println((c + 1).toChar)
    println(c.toInt)
    println((c - 'a').toShort)
    println(List(1.9, -1.9, 1e20).map(x => x.toInt))
    println(List("1", "22").map(s => s.toInt + 1))
    println("1.25".toDouble * 2)
    val x = 9
    val k = 3L
    println(x / k)
    println(x % k + 1)
    println(BigInt(10) == 10)
    println(BigInt(10).equals(BigInt(10)))
    println(BigInt(10) match { case v if v > 3 => "big"; case _ => "small" })
  }
}
