module kstr
fun go( n : int, s : string, acc : int ) : div int
  if n <= 0 then acc else go(n - 1, s, if (s ++ "x").is-empty then acc else acc + 1)
pub fun run( n : int ) : div int
  go(n, "a".repeat(500), 0)
