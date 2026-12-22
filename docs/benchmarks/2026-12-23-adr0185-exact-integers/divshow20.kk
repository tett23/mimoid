// Divides and shows an integer of 1966 bits, 20 times.
fun loop(n : int, a : int, b : int, sum : int) : div int
  if n == 0 then sum else loop(n - 1, a, b, sum + (a / (b + n)).show.count)

fun main()
  println(loop(20, pow(3, 1240), pow(3, 620), 0))
