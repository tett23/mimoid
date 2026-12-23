// Additions of integers that need a heap cell.
// quick: s/rep(20000, 0) - rep(19999, 0)/rep(500, 0) - rep(499, 0)/
noinline fun big(k : int, a : int) : div int
  if k <= 0 then a else big(k - 1, a * 2)
noinline fun fibp(n : int, a : int, b : int) : div int
  if n <= 0 then a else fibp(n - 1, b, a + b)
noinline fun rep(n : int, acc : int) : div int
  if n <= 0 then acc else rep(n - 1, (acc + fibp(300, 0, 1)) - fibp(299, 0, 1))
fun main() : <div,console> ()
  println(rep(20000, 0) - rep(19999, 0))
