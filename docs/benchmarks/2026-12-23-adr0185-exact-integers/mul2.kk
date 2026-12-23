fun loop(n : int, a : int, b : int, c : int, hits : int) : div int
  if n == 0 then hits else loop(n - 1, b, a, c, if a * b == c then hits + 1 else hits)

fun main()
  val a = pow(2, 100) + 3
  val b = pow(2, 101) + 5
  println(loop(1000000, a, b, a * b, 0))
