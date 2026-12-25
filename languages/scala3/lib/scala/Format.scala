package scala.runtime {
  // The conversions of `f"…"` (ADR 0313). The bits of `flags` are those of `src/lower/format.rs`:
  // 1 is `-`, 2 is `0`, 4 is `+`, 8 is the space, 16 is `(`, 32 is `,`.
  object Format {
    private def times(s: String, n: Int): String =
      if n <= 0 then "" else if n % 2 == 1 then s + times(s, n - 1) else times(s + s, n / 2)

    // The UTF-16 units of the character that the byte `b` starts.
    private def unitsOf(b: Int): Int = if b >= 240 then 2 else if b >= 128 && b < 192 then 0 else 1

    private def units(s: String, i: Int, acc: Int): Int =
      if i >= s.length then acc else units(s, i + 1, acc + unitsOf(__mimoid_scala_byte(s, i)))

    def pad(s: String, flags: Int, width: Int): String = {
      val fill = times(" ", width - units(s, 0, 0))
      if (flags & 1) != 0 then s + fill else fill + s
    }

    // The first `n` units of `s`.
    def cut(s: String, n: Int): String = cutFrom(s, n, 0)

    private def cutFrom(s: String, n: Int, i: Int): String =
      if i >= s.length then s
      else {
        val rest = n - unitsOf(__mimoid_scala_byte(s, i))
        if rest < 0 then __mimoid_scala_slice(s, 0, i) else cutFrom(s, rest, i + 1)
      }

    // The number with the digits `body`, which are zeros up to the width with the flag `0`.
    private def signed(body: String, negative: Boolean, flags: Int, width: Int): String = {
      val inParens = negative && (flags & 16) != 0
      val before =
        if inParens then "("
        else if negative then "-"
        else if (flags & 4) != 0 then "+"
        else if (flags & 8) != 0 then " "
        else ""
      val after = if inParens then ")" else ""
      val size = before.length + body.length + after.length
      val zeros = if (flags & 2) != 0 then times("0", width - size) else ""
      pad(before + zeros + body + after, flags, width)
    }

    private def groups(s: String, end: Int): String =
      if end <= 3 then __mimoid_scala_slice(s, 0, end)
      else groups(s, end - 3) + "," + __mimoid_scala_slice(s, end - 3, 3)

    private def grouped(s: String, flags: Int): String =
      if (flags & 32) != 0 then groups(s, s.length) else s

    // `text` is a whole number in decimal.
    def decimal(text: String, flags: Int, width: Int): String = {
      val negative = __mimoid_scala_byte(text, 0) == 45
      val digits = if negative then __mimoid_scala_slice(text, 1, text.length - 1) else text
      signed(grouped(digits, flags), negative, flags, width)
    }

    private def digitsOf(n: Long, bits: Int, letter: Int): String = {
      val d = (n & ((1L << bits) - 1L)).toInt
      val digit = (if d < 10 then d + 48 else d - 10 + letter).toChar.toString
      val rest = n >>> bits
      if rest == 0L then digit else digitsOf(rest, bits, letter) + digit
    }

    // `n` without a sign, in digits of `bits` bits. `letter` is the digit for 10.
    def radix(n: Long, bits: Int, letter: Int, flags: Int, width: Int): String =
      signed(digitsOf(n, bits, letter), false, flags, width)

    private def digitCount(s: String, i: Int): Int = {
      val c = if i < s.length then __mimoid_scala_byte(s, i) else 0
      if c >= 48 && c <= 57 then digitCount(s, i + 1) else i
    }

    private def number(s: String, i: Int, end: Int, acc: Long): Long =
      if i >= end then acc
      else {
        val c = __mimoid_scala_byte(s, i)
        number(s, i + 1, end, if c == 46 then acc else acc * 10L + (c - 48).toLong)
      }

    private def tenTo(n: Int): Long = if n == 0 then 1L else 10L * tenTo(n - 1)

    // `n / 10^places` to the nearest, and up from the middle. `n` has 18 digits at most.
    private def rounded(n: Long, places: Int): Long =
      if places > 18 then 0L
      else {
        val unit = tenTo(places)
        (n + unit / 2L) / unit
      }

    // The shortest digits of `x >= 0` as `(n, e)` with the value `n * 10^e`.
    private def shortest(x: Double): (Long, Int) = {
      val s = x.toString
      val point = digitCount(s, 0)
      val end = digitCount(s, point + 1)
      val isSmall = end < s.length && __mimoid_scala_byte(s, end + 1) == 45
      val from = if isSmall then end + 2 else end + 1
      val written = number(s, from, s.length, 0L).toInt
      (number(s, 0, end, 0L), (if isSmall then -written else written) - (end - point - 1))
    }

    // Write `unscaled / 10^places`.
    private def withPoint(unscaled: String, places: Int, flags: Int): String = {
      val s = times("0", places + 1 - unscaled.length) + unscaled
      val whole = grouped(__mimoid_scala_slice(s, 0, s.length - places), flags)
      if places == 0 then whole else whole + "." + __mimoid_scala_slice(s, s.length - places, places)
    }

    private def fixed(x: Double, places: Int, flags: Int): String = {
      val (n, e) = shortest(x)
      if e + places >= 0 then 
        withPoint(if n == 0L then "0" else n.toString + times("0", e + places), places, flags)
      else withPoint(rounded(n, 0 - e - places).toString, places, flags)
    }

    // `n * 10^e` with `count` digits, as the digits and the exponent of the first one.
    private def significant(x: Double, count: Int): (String, Int) = {
      val (n, e) = shortest(x)
      val s = n.toString
      if n == 0L then (times("0", count), 0)
      else if s.length <= count then (s + times("0", count - s.length), e + s.length - 1)
      else {
        val r = rounded(n, s.length - count).toString
        val exponent = e + s.length - 1
        if r.length > count then (__mimoid_scala_slice(r, 0, count), exponent + 1) else (r, exponent)
      }
    }

    private def scientific(x: Double, places: Int): String = {
      val (digits, exponent) = significant(x, places + 1)
      val size = if exponent < 0 then (0 - exponent).toString else exponent.toString
      val sign = if exponent < 0 then "e-" else "e+"
      withPoint(digits, places, 0) + sign + (if size.length < 2 then "0" + size else size)
    }

    private def general(x: Double, precision: Int, flags: Int): String = {
      val count = if precision == 0 then 1 else precision
      val (_, exponent) = significant(x, count)
      if x == 0.0 || exponent >= -4 && exponent < count then fixed(x, count - 1 - exponent, flags)
      else scientific(x, count - 1)
    }

    // `kind` is the letter of the conversion.
    def real(x: Double, kind: Int, precision: Int, flags: Int, width: Int): String = {
      val negative = x < 0.0 || x == 0.0 && 1.0 / x < 0.0
      val size = if negative then -x else x
      if x != x then pad("NaN", flags, width)
      else if size == 1.0 / 0.0 then signed("Infinity", negative, flags & -3, width)
      else {
        val body =
          if kind == 102 then fixed(size, precision, flags)
          else if kind == 101 then scientific(size, precision)
          else general(size, precision, flags)
        signed(body, negative, flags, width)
      }
    }
  }
}
