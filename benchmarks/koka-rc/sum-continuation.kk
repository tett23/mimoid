// Continuation-passing sum, 1,000,000 deep.
noinline fun sumk(n : int, k : int -> div int) : div int
  if n <= 0 then k(0) else sumk(n - 1, fn(r) k(r + n))
fun main() : <div,console> ()
  println(sumk(1000, fn(r) r))
  println(sumk(1000000, fn(r) r))
