// Length of a list of 1,000,000 cells in continuation-passing style.
noinline fun len(xs : list<int>, k : int -> div int) : div int
  match xs
    Nil -> k(0)
    Cons(_, r) -> len(r, fn(n) k(n + 1))
fun main() : <div,console> ()
  println(len(list(1, 1000000), fn(r) r))
