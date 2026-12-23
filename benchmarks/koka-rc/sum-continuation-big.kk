// Continuation-passing sum with integers that need a heap cell.
noinline fun big(k : int, a : int) : div int
  if k <= 0 then a else big(k - 1, a * 2)
noinline fun sumk(n : int, b : int, k : int -> div int) : div int
  if n <= 0 then k(b) else sumk(n - 1, b, fn(r) k(r + n))
fun main() : <div,console> ()
  val b = big(100, 1)
  println(sumk(1000000, b, fn(r) r) - b)
