// The product of two integers of 31 words, whose results are compared and dropped.
fun loop(n : int, a : int, b : int, c : int, hits : int) : div int
  if n == 0 then hits else loop(n - 1, b, a, c, if a * b == c then hits + 1 else hits)

fun main()
  val a = pow(3, 1240)
  val b = pow(3, 1239)
  println(loop(20000, a, b, a * b, 0))
