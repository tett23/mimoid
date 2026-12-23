// Higher-order functions over lists, a function kept in a list, and an effect handler.
effect failing
  ctl fail(n : int) : int
noinline fun composed(f : int -> int, g : int -> int) : (int -> int)
  fn(x) f(g(x))
fun work(k : int) : int
  val h = composed(fn(x) x + 1, composed(fn(x) x * 2, fn(x) (x + k) % 1009))
  list(1, 40).map(h).filter(fn(x) x % 3 != 0).foldl(0, fn(a, x) (a * 7 + x) % 1000003)
fun risky(k : int) : failing int
  if k % 5 == 0 then fail(k) else k
fun caught(k : int) : int
  with ctl fail(m) m + 1
  risky(k) + 1
fun loop(n : int, acc : int) : div int
  if n <= 0 then acc else loop(n - 1, (acc + work(n) + caught(n)) % 1000003)
fun main() : <div,console> ()
  println(loop(4000, 0))
