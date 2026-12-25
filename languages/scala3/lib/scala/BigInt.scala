package scala {
  // An integer without a bound: `raw` is an exact integer (ADR 0312).
  class BigInt(val raw: ExactInteger) {
    def +(that: BigInt): BigInt = new BigInt(__mimoid_scala_exact_add(raw, that.raw))
    def -(that: BigInt): BigInt = new BigInt(__mimoid_scala_exact_sub(raw, that.raw))
    def *(that: BigInt): BigInt = new BigInt(__mimoid_scala_exact_mul(raw, that.raw))
    def /(that: BigInt): BigInt = {
      that.divides(this)
      new BigInt(__mimoid_scala_exact_quot(raw, that.raw))
    }
    def %(that: BigInt): BigInt = {
      that.divides(this)
      new BigInt(__mimoid_scala_exact_rem(raw, that.raw))
    }
    def /%(that: BigInt): (BigInt, BigInt) = (this / that, this % that)
    def mod(that: BigInt): BigInt =
      if that.signum <= 0 then throw new ArithmeticException("BigInteger: modulus not positive")
      else {
        val r = this % that
        if r.signum < 0 then r + that else r
      }
    def divides(that: BigInt): Unit =
      if signum == 0 then
        throw new ArithmeticException(
          if that.isValidLong then "/ by zero" else "BigInteger divide by zero")
    def <<(n: Int): BigInt = new BigInt(
      if n >= 0 then __mimoid_scala_exact_shl(raw, n) else __mimoid_scala_exact_shr(raw, -n))
    def >>(n: Int): BigInt = new BigInt(
      if n >= 0 then __mimoid_scala_exact_shr(raw, n) else __mimoid_scala_exact_shl(raw, -n))
    def <(that: BigInt): Boolean = __mimoid_scala_exact_lt(raw, that.raw)
    def <=(that: BigInt): Boolean = !(that < this)
    def >(that: BigInt): Boolean = that < this
    def >=(that: BigInt): Boolean = !(this < that)
    def compare(that: BigInt): Int = if this < that then -1 else if that < this then 1 else 0
    def isSame(that: BigInt): Boolean = __mimoid_scala_exact_eq(raw, that.raw)
    override def equals(that: Any): Boolean = that match {
      case n: BigInt => isSame(n)
      case _ => false
    }
    def negated: BigInt = new BigInt(__mimoid_scala_exact_neg(raw))
    def signum: Int = {
      val zero = __mimoid_scala_exact(0L)
      if __mimoid_scala_exact_lt(raw, zero) then -1 else if __mimoid_scala_exact_lt(zero, raw) then 1 else 0
    }
    def abs: BigInt = if signum < 0 then negated else this
    def min(that: BigInt): BigInt = if that < this then that else this
    def max(that: BigInt): BigInt = if this < that then that else this
    def pow(n: Int): BigInt =
      if n < 0 then throw new ArithmeticException("Negative exponent")
      else power(n, scala.runtime.Numbers.bigInt(1L))
    def power(n: Int, acc: BigInt): BigInt =
      if n == 0 then acc
      else (this * this).power(n / 2, if n % 2 == 1 then acc * this else acc)
    def gcd(that: BigInt): BigInt = if that.signum == 0 then abs else that.gcd(this % that)
    def bitLength: Int = __mimoid_scala_exact_bits(if signum < 0 then __mimoid_scala_exact_add(raw, __mimoid_scala_exact(1L)) else raw)
    def toLong: Long = __mimoid_scala_exact_low(raw)
    def toInt: Int = toLong.toInt
    def toDouble: Double = {
      val m = abs
      val x: Double =
        if m.bitLength > 1024 then __mimoid_scala_infinity()
        else __mimoid_scala_ratio(m.raw, __mimoid_scala_exact(1L))
      if signum < 0 then -x else x
    }
    def isValidInt: Boolean = bitLength < 32
    def isValidLong: Boolean = bitLength < 64
    override def toString: String = __mimoid_scala_exact_text(raw)
  }
}
