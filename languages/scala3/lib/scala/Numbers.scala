package scala.runtime {
  // The failures and the conversions of numbers (ADR 0312).
  object Numbers {
    def divideByZero(): Int = throw new ArithmeticException("/ by zero")

    def noElement(i: Int, length: Int): Int =
      throw new ArrayIndexOutOfBoundsException("Index " + i + " out of bounds for length " + length)

    def arrayCopyNull(): Unit = throw new NullPointerException("arraycopy")

    def arrayCopyOutOfBounds(): Unit = throw new ArrayIndexOutOfBoundsException("arraycopy")

    def noCharacter(i: Int, length: Int): Int =
      throw new StringIndexOutOfBoundsException("Index " + i + " out of bounds for length " + length)

    def substring(s: String, from: Int, until: Int): String =
      if from < 0 || until > s.length || from > until then
        throw new StringIndexOutOfBoundsException(
          "Range [" + from + ", " + until + ") out of bounds for length " + s.length)
      else __mimoid_scala_slice(s, from, until - from)

    def substringFrom(s: String, from: Int): String = substring(s, from, s.length)

    def startsWith(s: String, prefix: String): Boolean = {
      val plen = prefix.length
      if plen > s.length then false
      else __mimoid_scala_slice(s, 0, plen) == prefix
    }

    def endsWith(s: String, suffix: String): Boolean = {
      val slen = suffix.length
      val len = s.length
      if slen > len then false
      else __mimoid_scala_slice(s, len - slen, slen) == suffix
    }

    def stripPrefix(s: String, prefix: String): String =
      if startsWith(s, prefix) then __mimoid_scala_slice(s, prefix.length, s.length - prefix.length)
      else s

    def stripSuffix(s: String, suffix: String): String =
      if endsWith(s, suffix) then __mimoid_scala_slice(s, 0, s.length - suffix.length)
      else s

    // Whether `c` is the zero of a set of decimal digits of Unicode.
    private def isZero(c: Int): Boolean = c match {
      case 1632 | 1776 | 1984 | 2406 | 2534 | 2662 | 2790 | 2918 | 3046 | 3174 | 3302 | 3430 | 3558 => true
      case 3664 | 3792 | 3872 | 4160 | 4240 | 6112 | 6160 | 6470 | 6608 | 6784 | 6800 | 6992 | 7088 => true
      case 7232 | 7248 | 42528 | 43216 | 43264 | 43472 | 43504 | 43600 | 44016 | 65296 => true
      case _ => false
    }

    private def digitOf(c: Int): Int = {
      val low = c & 15
      if low < 10 && isZero(c - low) then low
      else if low >= 6 && isZero(c - low + 6) then low - 6
      else -1
    }

    // The digit at the byte `i` and 16 for each of its bytes, or -1.
    private def digitAt(s: String, i: Int, n: Int): Int = {
      val a = __mimoid_scala_byte(s, i)
      if a >= 48 && a <= 57 then a - 32
      else if a >= 194 && a < 224 && i + 1 < n then {
        val d = digitOf((a & 31) << 6 | __mimoid_scala_byte(s, i + 1) & 63)
        if d < 0 then d else d + 32
      } else if a >= 224 && a < 240 && i + 2 < n then {
        val b = __mimoid_scala_byte(s, i + 1) & 63
        val d = digitOf((a & 15) << 12 | b << 6 | __mimoid_scala_byte(s, i + 2) & 63)
        if d < 0 then d else d + 48
      } else -1
    }

    // The negative number of the digits, or 1 if there is another character or it is below `min`.
    private def negative(s: String, i: Int, n: Int, acc: Long, min: Long): Long =
      if i >= n then acc
      else {
        val d = digitAt(s, i, n)
        if d < 0 || acc < min / 10 || acc * 10 < min + (d & 15) then 1L
        else negative(s, i + (d >> 4), n, acc * 10 - (d & 15), min)
      }

    private def read(s: String, min: Long): Option[Long] = {
      val n = s.length
      val sign = if n == 0 then 0 else __mimoid_scala_byte(s, 0)
      val start = if sign == 43 || sign == 45 then 1 else 0
      if start >= n then None
      else {
        val r = negative(s, start, n, 0L, if sign == 45 then min else min + 1L)
        if r > 0L then None else Some(if sign == 45 then r else -r)
      }
    }

    private def invalid(s: String): Long =
      throw new NumberFormatException("For input string: \"" + s + "\"")

    private def unsignedDigit(c: Int, radix: Int): Int = {
      val d =
        if c >= 48 && c <= 57 then c - 48
        else if c >= 65 && c <= 90 then c - 55
        else if c >= 97 && c <= 122 then c - 87
        else -1
      if d >= 0 && d < radix then d else -1
    }

    private def parseUnsignedLoop(s: String, i: Int, n: Int, radix: Long, acc: Long, limit: Long): Long =
      if i >= n then acc
      else {
        val d = unsignedDigit(__mimoid_scala_byte(s, i), radix.toInt)
        if d < 0 then invalid(s)
        else {
          val maxBefore = limit / radix
          if acc > maxBefore || acc * radix > limit - d.toLong then
            throw new NumberFormatException(
              "String value " + s + " exceeds range of unsigned int.")
          else parseUnsignedLoop(s, i + 1, n, radix, acc * radix + d.toLong, limit)
        }
      }

    def parseUnsignedInt(s: String, radix: Int): Int = {
      if s == null then throw new NumberFormatException("Cannot parse null string")
      else if radix < 2 then
        throw new NumberFormatException("radix " + radix + " less than Character.MIN_RADIX")
      else if radix > 36 then
        throw new NumberFormatException("radix " + radix + " greater than Character.MAX_RADIX")
      else {
        val n = s.length
        if n == 0 then invalid(s)
        else {
          val first = __mimoid_scala_byte(s, 0)
          if first == 45 then
            throw new NumberFormatException("Illegal leading minus sign on unsigned string " + s + ".")
          else {
            val start = if first == 43 then 1 else 0
            if start >= n then invalid(s)
            else parseUnsignedLoop(s, start, n, radix.toLong, 0L, 4294967295L).toInt
          }
        }
      }
    }

    def parseUnsignedInt10(s: String): Int = parseUnsignedInt(s, 10)

    def rotateLeftLong(i: Long, distance: Int): Long = {
      val d = distance & 63
      if d == 0 then i else (i << d) | (i >>> (64 - d))
    }

    private def small(s: String, min: Long): Long = read(s, -2147483648L) match {
      case Some(n) =>
        if n < min || n > -1L - min then
          throw new NumberFormatException("Value out of range. Value:\"" + s + "\" Radix:10")
        else n
      case None => invalid(s)
    }

    private def orInvalid(s: String, min: Long): Long = read(s, min) match {
      case Some(n) => n
      case None => invalid(s)
    }

    private def isSpace(c: Int): Boolean = c <= 32

    private def skipSpaces(s: String, i: Int, n: Int): Int =
      if i < n && isSpace(__mimoid_scala_byte(s, i)) then skipSpaces(s, i + 1, n) else i

    private def dropSpaces(s: String, start: Int, n: Int): Int =
      if n > start && isSpace(__mimoid_scala_byte(s, n - 1)) then dropSpaces(s, start, n - 1) else n

    private def trimmed(s: String): String = {
      val start = skipSpaces(s, 0, s.length)
      __mimoid_scala_slice(s, start, dropSpaces(s, start, s.length) - start)
    }

    // The byte at `i`, or 0 at the end.
    private def at(s: String, i: Int): Int = if i < s.length then __mimoid_scala_byte(s, i) else 0

    private def digits(s: String, i: Int): Int = {
      val c = at(s, i)
      if c >= 48 && c <= 57 then digits(s, i + 1) else i
    }

    private def hexDigit(c: Int): Int =
      if c >= 48 && c <= 57 then c - 48
      else if c >= 97 && c <= 102 then c - 87
      else if c >= 65 && c <= 70 then c - 55
      else -1

    private def hexDigits(s: String, i: Int): Int =
      if hexDigit(at(s, i)) >= 0 then hexDigits(s, i + 1) else i

    private def isSign(c: Int): Boolean = c == 43 || c == 45

    // The end of the number whose digits end at `i`: `f` or `d` can follow.
    private def isEnd(s: String, i: Int): Boolean = {
      val c = at(s, i)
      i == s.length || (c == 70 || c == 102 || c == 68 || c == 100) && i + 1 == s.length
    }

    private def hexValue(s: String, i: Int, end: Int, acc: BigInt): BigInt =
      if i >= end then acc
      else {
        val d = hexDigit(__mimoid_scala_byte(s, i))
        hexValue(s, i + 1, end, if d < 0 then acc else acc * 16 + d)
      }

    // The number after `0x`. The exponent must be there.
    private def hex(s: String, start: Int): Option[Double] = {
      val point = hexDigits(s, start)
      val last = if at(s, point) == 46 then hexDigits(s, point + 1) else point
      val places = if last > point then last - point - 1 else 0
      val p = at(s, last)
      val power = if isSign(at(s, last + 1)) then last + 2 else last + 1
      val end = digits(s, power)
      if point - start + places == 0 || p != 112 && p != 80 || end == power || !isEnd(s, end) then None
      else {
        val m = hexValue(s, start, last, bigInt(0L))
        val written = read(__mimoid_scala_slice(s, power, end - power), -1000000000L).getOrElse(999999999L)
        val e = (if at(s, last + 1) == 45 then -written else written) - 4L * places
        val bits = e + m.bitLength
        if m.signum == 0 || bits < -1080L then Some(0.0)
        else if bits > 1024L then Some(__mimoid_scala_infinity())
        else if e >= 0L then Some(__mimoid_scala_ratio((m << e.toInt).raw, bigInt(1L).raw))
        else Some(__mimoid_scala_ratio(m.raw, (bigInt(1L) << (-e).toInt).raw))
      }
    }

    // The number in `s`, which has no spaces around it.
    private def real(s: String): Option[Double] = {
      val start = if isSign(at(s, 0)) then 1 else 0
      val word = __mimoid_scala_slice(s, start, s.length - start)
      val value: Option[Double] =
        if word == "NaN" then Some(__mimoid_scala_nan())
        else if word == "Infinity" then Some(__mimoid_scala_infinity())
        else if at(word, 0) == 48 && (at(word, 1) == 120 || at(word, 1) == 88) then hex(word, 2)
        else {
          val point = digits(word, 0)
          val last = if at(word, point) == 46 then digits(word, point + 1) else point
          val count = if last > point then last - 1 else point
          val e = at(word, last)
          val power = if isSign(at(word, last + 1)) then last + 2 else last + 1
          val end = digits(word, power)
          if count == 0 then None
          else if e == 69 || e == 101 then
            if end > power && isEnd(word, end) then Some(__mimoid_scala_read(__mimoid_scala_slice(word, 0, end))) else None
          else if isEnd(word, last) then Some(__mimoid_scala_read(__mimoid_scala_slice(word, 0, last) + "e0"))
          else None
        }
      value match {
        case Some(x) => Some(if at(s, 0) == 45 then -x else x)
        case None => None
      }
    }

    def bigInt(n: Long): BigInt = new BigInt(__mimoid_scala_exact(n))

    private def bigDigits(s: String, i: Int, n: Int, acc: BigInt): BigInt =
      if i >= n then acc
      else {
        val d = digitAt(s, i, n)
        if d < 0 then { invalid(s); acc } else bigDigits(s, i + (d >> 4), n, acc * 10 + (d & 15))
      }

    def readBigInt(s: String): BigInt = {
      val start = if isSign(at(s, 0)) then 1 else 0
      if start >= s.length then throw new NumberFormatException("Zero length BigInteger")
      else {
        val n = bigDigits(s, start, s.length, bigInt(0L))
        if at(s, 0) == 45 then n.negated else n
      }
    }

    extension (s: String) {
      def toInt: Int = orInvalid(s, -2147483648L).toInt
      def toLong: Long = orInvalid(s, -9223372036854775807L - 1L)
      def toShort: Short = small(s, -32768L).toShort
      def toByte: Byte = small(s, -128L).toByte
      def toIntOption: Option[Int] = read(s, -2147483648L) match {
        case Some(n) => Some(n.toInt)
        case None => None
      }
      def toLongOption: Option[Long] = read(s, -9223372036854775807L - 1L)
      def toShortOption: Option[Short] = read(s, -32768L) match {
        case Some(n) => Some(n.toShort)
        case None => None
      }
      def toByteOption: Option[Byte] = read(s, -128L) match {
        case Some(n) => Some(n.toByte)
        case None => None
      }
      def toDouble: Double = {
        val t = trimmed(s)
        real(t) match {
          case Some(x) => x
          case None =>
            throw new NumberFormatException(
              if t.length == 0 then "empty String" else "For input string: \"" + t + "\"")
        }
      }
      def toDoubleOption: Option[Double] = real(trimmed(s))
    }
  }
}
