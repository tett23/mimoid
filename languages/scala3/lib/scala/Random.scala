package scala.runtime {
  object RandomState {
    var uniquifier: Long = 8682522807148012L

    def nextDefaultSeed(): Long = {
      uniquifier = uniquifier * 1181783497276652981L
      uniquifier ^ __mimoid_scala_monotonic_now()
    }
  }
}

package scala.util {
  class Random(initSeed: Long) extends scala.Serializable {
    private var seed: Long = (initSeed ^ 0x5DEECE66DL) & ((1L << 48) - 1L)

    def this() = this(scala.runtime.RandomState.nextDefaultSeed())

    def setSeed(s: Long): Unit = {
      seed = (s ^ 0x5DEECE66DL) & ((1L << 48) - 1L)
    }

    protected def next(bits: Int): Int = {
      seed = (seed * 0x5DEECE66DL + 0xBL) & ((1L << 48) - 1L)
      (seed >>> (48 - bits)).toInt
    }

    def nextInt(): Int = next(32)

    def nextIntBounded(n: Int): Int =
      if n <= 0 then
        throw new IllegalArgumentException("bound must be positive")
      else if (n & -n) == n then
        ((n.toLong * next(31).toLong) >> 31).toInt
      else {
        var bits = next(31)
        var v = bits % n
        while bits - v + (n - 1) < 0 do {
          bits = next(31)
          v = bits % n
        }
        v
      }

    def nextLong(): Long =
      (next(32).toLong << 32) + next(32).toLong

    def nextBoolean(): Boolean = next(1) != 0

    def nextFloat(): Float =
      next(24).toFloat / 16777216.0f

    def nextDouble(): Double =
      ((next(26).toLong << 27) + next(27).toLong).toDouble / 9007199254740992.0
  }

  object Random {
    private lazy val defaultInstance: Random = new Random()

    def default(): Random = defaultInstance
    def make(): Random = new Random()
    def makeSeeded(seed: Long): Random = new Random(seed)
  }
}
