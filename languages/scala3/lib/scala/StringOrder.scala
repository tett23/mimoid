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
    private def fromCharsLoop(chars: Array[Char], i: Int, n: Int, acc: String): String =
      if i >= n then acc
      else fromCharsLoop(chars, i + 1, n, acc + chars(i).toString)

    def fromChars(chars: Array[Char]): String =
      fromCharsLoop(chars, 0, chars.length, "")

    private def skipSpaces(s: String, i: Int, n: Int): Int =
      if i < n && __mimoid_scala_byte(s, i) <= 32 then skipSpaces(s, i + 1, n) else i

    private def dropSpaces(s: String, start: Int, n: Int): Int =
      if n > start && __mimoid_scala_byte(s, n - 1) <= 32 then dropSpaces(s, start, n - 1) else n

    def trim(s: String): String = {
      val start = skipSpaces(s, 0, s.length)
      __mimoid_scala_slice(s, start, dropSpaces(s, start, s.length) - start)
    }

    private def stripMarginLine(s: String, lineStart: Int, n: Int, marginChar: Int, acc: String): String = {
      if lineStart >= n then acc
      else {
        var lineEnd = lineStart
        while lineEnd < n && __mimoid_scala_byte(s, lineEnd) != 10 do {
          lineEnd = lineEnd + 1
        }
        val nextLine = if lineEnd < n then lineEnd + 1 else n
        var ws = lineStart
        while ws < lineEnd && __mimoid_scala_byte(s, ws) <= 32 do {
          ws = ws + 1
        }
        val contentStart =
          if ws < lineEnd && __mimoid_scala_byte(s, ws) == marginChar then ws + 1
          else lineStart
        val chunk = __mimoid_scala_slice(s, contentStart, nextLine - contentStart)
        stripMarginLine(s, nextLine, n, marginChar, acc + chunk)
      }
    }

    def stripMargin(s: String): String =
      stripMarginLine(s, 0, s.length, 124, "")
  }
}
