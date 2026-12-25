module Lib
let max _ _ = 77
let v = 40
type Shape = Dot | Line of int
let (|Even|Odd|) n = if n % 2 = 0 then Even else Odd
let (|Big|_|) n = if n > 10 then Some(n - 10) else None
[<Literal>]
let Limit = 6
module Text =
    let length (s: string) = 100 + s.Length
