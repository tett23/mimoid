// Naive fib and list sums with integers that fit in 63 bits.
// quick: s/fib(35)/fib(27)/; s/rp(20000, 0)/rp(500, 0)/
noinline fun fib(n : int) : div int
  if n <= 1 then n else fib(n - 1) + fib(n - 2)
noinline fun mk(n : int, xs : list<int>) : div list<int>
  if n <= 0 then xs else mk(n - 1, Cons(n, xs))
noinline fun sm(xs : list<int>, a : int) : div int
  match xs
    Nil -> a
    Cons(x, r) -> sm(r, a + x)
noinline fun rp(n : int, a : int) : div int
  if n <= 0 then a else rp(n - 1, a + sm(mk(1000, Nil), 0))
fun main() : <div,console> ()
  println(fib(35))
  println(rp(20000, 0))
