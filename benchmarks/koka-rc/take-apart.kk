// Builds and takes apart a pair of integers that need a heap cell.
// quick: s/loop(1000000/loop(50000/
noinline fun big(k : int, a : int) : div int
  if k <= 0 then a else big(k - 1, a * 2)
noinline fun one(c : int, x : int) : div int
  val p = if c > 3 then (x + 1, x + 2) else (x + 3, x + 1)
  match p
    (a, b) -> a - b
noinline fun loop(n : int, acc : int, bb : int) : div int
  if n <= 0 then acc else loop(n - 1, acc + one(n, bb), bb)
fun main() : <div,console> ()
  println(loop(1000000, 0, big(100,1)))
