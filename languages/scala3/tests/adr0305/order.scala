object Main:
  def show(a: String, b: String): Unit =
    println(a + " " + b + ": " + (a < b) + " " + (a <= b) + " " + (a > b) + " " + (a >= b))
  def smaller(a: String, b: String): String = if a < b then a else b
  val top: String = "top"
  def main(args: Array[String]): Unit =
    show("b", "a")
    show("a", "ab")
    show("ab", "a")
    show("a", "a")
    show("", "")
    show("", "a")
    show("Z", "a")
    show("a" + "x", "ax")
    // U+00E9, U+D7FF, U+E000, U+FF61, U+FFFD, U+10000, U+1F600, U+10FFFF
    show("z", "\u00E9")
    show("\uD83D\uDE00", "\uFF61")
    show("\uFF61", "\uD83D\uDE00")
    show("\uD800\uDC00", "\uE000")
    show("\uD7FF", "\uD800\uDC00")
    show("\uE000", "\uFFFD")
    show("\uD83D\uDE00", "\uD83D\uDE01")
    show("\uDBFF\uDFFF", "\uFFFD")
    show("x\uD83D\uDE00", "x\uFF61y")
    println(smaller("pear", "apple"))
    println(top < "tot")
    val s = "b"
    var t: String = "a"
    println(s > t && !(t >= s))
    t += "z"
    println(t < s)
    println("a" < "b" == true)
