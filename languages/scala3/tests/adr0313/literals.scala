case class P(x: Int, name: String)
object Main {
  def name(): String = "n"
  def row(name: String, count: Int, share: Double): String =
    f"$name%-8s|$count%5d|${share * 100}%6.2f%%"
  def main(args: Array[String]): Unit = {
    println(row("ab", 12, 0.5))
    println(row("abcdefghij", 123456, 1.0 / 3))
    val p = P(3, "q")
    println(f"${p.x}%03d ${p.name}%s ${p}%12s")
    println(f"a\tb\u00e9 $$${p.x}%d \\")
    println(f"${name()}%3s")
    println(f"""${p.x}%d "quoted" 100%%""")
    println(f"plain")
    println(f"")
    println(f"$$${p.x}%d")
    val xs = List(1.25, 2.5)
    xs.foreach(x => println(f"$x%.1f"))
    List(("a", 1), ("b", 22)).foreach { case (k, v) => println(f"$k%s=$v%3d") }
    println(f"${List(1, 2)}%s ${Some(1)}")
    val ok = p.x > 2
    println(f"$ok%b ${!ok}%6b")
    println(s"100% $ok%b")
    println(raw"a\n%d")
    println("\ud83d\ude00".length > 1)
    println('\ud800'.toInt)
    println('\u00e9'.toInt)
    println('\b'.toInt)
    println(raw"\u00e9" + """\u00e9""")
    println(s"a\u00e9b\\\'")
    println("a\uuu00e9b")
  }
}
