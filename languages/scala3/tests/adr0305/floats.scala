case class P(x: Float, y: Double)
object Main {
  def half(x: Float): Float = x / 2
  def id[A](x: A): A = x
  def main(args: Array[String]): Unit = {
    println(0.1f); println(0.1f + 0.2f); println(0.1f * 3); println(1.0f / 3); println(1 / 3f); println(0.1f - 0.3f)
    println(0.1f.toDouble); println(0.1f + 0.2); println(0.1.toFloat); println((0.1 + 0.2).toFloat)
    println(16777217 == 16777216f); println(16777217.toFloat); println(16777216f + 1f)
    println(9007199791611905L.toFloat); println(Long.MaxValue.toFloat); println(-9007199791611905L.toFloat)
    println(9007199254740993L.toFloat); println(9007200328482816L.toFloat); println(9007200328482817L.toFloat); println(9007200865353729L.toFloat)
    println(Float.MaxValue); println(Float.MinPositiveValue); println(Float.MinValue); println(Float.NaN); println(Float.PositiveInfinity)
    println(Float.MaxValue * 2); println(-0.0f); println(1e10f); println(1.0E-5f); println(3.4e-40f); println(1.17549435E-38f); println(2e-45f)
    println(33554432f); println(9999999f); println(1e7f); println(8.5e9f); println(1.1754942E-38f); println(9.8E-45f); println(2.3509887E-38f)
    val f: Float = 3
    println(f); println(-f); println(half(7)); println(half(f) == 1.5)
    val l = 123456789L
    val g: Float = l.toFloat
    println(g); println(g + 1); println(l * 1.5f)
    var s = 0f
    var i = 0
    while (i < 10) { s += 0.1f; i += 1 }
    println(s)
    println(P(0.1f, 0.1f)); println(P(0.1f, 0.1f) == P(0.1f, 0.1)); println(List(0.1f, 0.2f)); println(Some(0.7f))
    println(List(0.1f, 0.2f, 0.3f).sum); println(List(0.1f, 0.2f).map(_ * 3)); println(id(0.1f)); println(id(0.1f) + 1)
    println(s"${0.1f} ${f}"); println("a" + 0.3f); println(f"${0.1f}%.10f ${0.1f}%s")
    println(math.round(2.5f)); println(math.round(-2.5f)); println(math.round(3e10f)); println(math.round(0.49999997f)); println(math.round(Float.NaN)); println(math.round(8388609f))
    println(math.abs(-0.1f)); println(math.max(0.1f, 2)); println(math.min(0.1f, 0.2f)); println(math.max(0.1f, 0.05))
    println(3.99f.toInt); println(1e10f.toInt); println(1e10f.toLong)
    println(0.1f == 0.1); println(0.1f < 0.1); println(0.5f == 0.5); println(0.3f match { case 0.3f => "y"; case _ => "n" })
    val a = Array(0.1f, 0.2f); a(0) += 0.7f; println(a(0)); println((0.1f, 1)._1)
    val xs: List[Float] = List(1, 2.5f); println(xs)
    println(if i > 3 then 0.1f else 0.2f); println(0.1f.toString + "x"); println('a' + 0.5f); println(0.1f :: Nil)
    println(16777217 + 0f); println(1.0E23.toFloat); println(1e-50.toFloat); println(1e39.toFloat)
  }
}
