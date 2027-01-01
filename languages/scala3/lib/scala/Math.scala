package scala {
  object math {
    val Pi: Double = 3.141592653589793
    val E: Double = 2.718281828459045

    def abs(x: Int): Int = if x < 0 then -x else x
    def min(a: Int, b: Int): Int = if a <= b then a else b
    def max(a: Int, b: Int): Int = if a >= b then a else b
    def signum(x: Int): Int = if x < 0 then -1 else if x > 0 then 1 else 0
    def sqrt(x: Double): Double = __mimoid_scala_sqrt(x)
    def round(x: Double): Long = __mimoid_scala_round(x)
    def ceil(x: Double): Double = __mimoid_scala_ceil(x)
    def floor(x: Double): Double = __mimoid_scala_floor(x)
  }
}

package scala.math {
  trait Ordering[A] {
    def compare(x: A, y: A): Int
    def lt(x: A, y: A): Boolean = compare(x, y) < 0
    def lteq(x: A, y: A): Boolean = compare(x, y) <= 0
    def gt(x: A, y: A): Boolean = compare(x, y) > 0
    def gteq(x: A, y: A): Boolean = compare(x, y) >= 0
    def equiv(x: A, y: A): Boolean = compare(x, y) == 0
    def min[U <: A](x: U, y: U): U = if lteq(x, y) then x else y
    def max[U <: A](x: U, y: U): U = if gteq(x, y) then x else y
  }

  given Ordering[Int] with {
    def compare(x: Int, y: Int): Int =
      if x < y then -1 else if x > y then 1 else 0
  }

  given Ordering[String] with {
    def compare(x: String, y: String): Int =
      scala.runtime.StringOrder.compare(x, y)
  }
}
