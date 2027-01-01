package scala.runtime {
  // `<`, `<=`, `>` and `>=` of strings: the order of the UTF-16 units (ADR 0305, 7). A string is
  // UTF-8, whose bytes have the order of the code points. The two orders differ only between
  // U+E000..U+FFFF, which start with 0xEE or 0xEF, and the characters above, which start with
  // 0xF0..0xF4 and whose units are surrogates (0xD800..0xDFFF).
  private def unitOrder(byte: Int): Int =
    if byte == 0xEE || byte == 0xEF then byte + 16 else byte

  private def compareFrom(a: String, b: String, i: Int): Int =
    if i == a.length then i - b.length
    else if i == b.length then 1
    else if a.charAt(i) == b.charAt(i) then compareFrom(a, b, i + 1)
    else unitOrder(a.charAt(i).toInt) - unitOrder(b.charAt(i).toInt)

  private def upperFrom(s: String, start: Int, i: Int, acc: String): String =
    if i == s.length then
      if start == 0 then s
      else if start < i then acc + s.substring(start, i)
      else acc
    else {
      val b = s.charAt(i).toInt
      if b >= 97 && b <= 122 then {
        val prefix = if start < i then acc + s.substring(start, i) else acc
        upperFrom(s, i + 1, i + 1, prefix + (b - 32).toChar.toString)
      } else upperFrom(s, start, i + 1, acc)
    }

  private def lowerFrom(s: String, start: Int, i: Int, acc: String): String =
    if i == s.length then
      if start == 0 then s
      else if start < i then acc + s.substring(start, i)
      else acc
    else {
      val b = s.charAt(i).toInt
      if b >= 65 && b <= 90 then {
        val prefix = if start < i then acc + s.substring(start, i) else acc
        lowerFrom(s, i + 1, i + 1, prefix + (b + 32).toChar.toString)
      } else lowerFrom(s, start, i + 1, acc)
    }

  object StringOrder {
    def compare(a: String, b: String): Int = compareFrom(a, b, 0)
    def toUpperCase(s: String): String = upperFrom(s, 0, 0, "")
    def toLowerCase(s: String): String = lowerFrom(s, 0, 0, "")
  }
}
