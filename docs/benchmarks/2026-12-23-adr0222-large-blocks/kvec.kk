module kvec
import std/core/vector
fun go( n : int, acc : int ) : div int
  if n <= 0 then acc else go(n - 1, acc + vector(64, n).length)
pub fun run( n : int ) : div int
  go(n, 0)
