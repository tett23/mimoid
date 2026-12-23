// The greatest common divisor of two integers, TIMES times.
fun euclid(a : int, b : int, steps : int) : div int
  if b == 0 then steps * 10 + a else euclid(b, a % b, steps + 1)

fun repeat(n : int, a : int, b : int, last : int) : div int
  if n == 0 then last else repeat(n - 1, a, b, euclid(a, b, 0))

fun main()
  println(repeat(TIMES, pow(3, THREES), pow(7, SEVENS), 0))
