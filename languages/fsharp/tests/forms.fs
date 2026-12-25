module Main

type Point = { X: int; Y: int }
type Named<'a> = { Name: string; Value: 'a; Y: float }

type Counter(start: int, step: int) =
  let mutable n = start
  member _.Next() =
    n <- n + step
    n

type Scale(factor: float) =
  member _.Of(x: float) = x * factor

type Origin() =
  member _.X = 0

let name =
  function
  | 0 -> "zero"
  | n when n < 0 -> "negative"
  | _ -> "positive"

let orZero = function Some x -> x | None -> 0

let curried a = function
  | 0 -> a
  | b -> a * b

let addLater = fun a b -> a + b

let show p = printfn "%d %d" p.X p.Y

let traced text x =
  printfn "%s" text
  x

let guarded fails =
  try
    try
      if fails then failwith "failed"
      printfn "body"
      1
    finally
      printfn "finally"
  with e ->
    printfn "handler"
    2

let sizeOf (xs: int[]) =
  match xs with
  | [||] -> "none"
  | _ -> "some"

let isEmpty xs =
  match xs with
  | [] -> true
  | _ -> false

let counted () =
  let mutable n = 0
  try
    n <- n + 1
  finally
    n <- n * 10
  n

[<EntryPoint>]
let main _ =
  printfn "%s %s %s" (name 0) (name -5) (name 5)
  printfn "%d %d" (orZero (Some 3)) (orZero None)
  printfn "%d %d" (curried 4 0) (curried 4 5)
  printfn "%d" (addLater 1 2)
  printfn "%s" (String.concat "," (List.map (function 1 -> "one" | _ -> "other") [ 1; 2 ]))
  let p = { X = 1; Y = 2 }
  show { p with X = 5 }
  show { p with Y = 7; X = 6 }
  show p
  show { traced "copied" p with Y = traced "Y" 1; X = traced "X" 2 }
  show { Y = traced "Y" 1; X = traced "X" 2 }
  let named = { Name = "a"; Value = 1; Y = 0.5 }
  let other = { named with Name = "b"; Y = 1.5 }
  printfn "%s %d %.1f" other.Name other.Value other.Y
  let c = new Counter(10, 2)
  printfn "%d" (c.Next())
  printfn "%d" (c.Next())
  let s = new Scale(2.0)
  printfn "%.1f" (s.Of 1.5)
  let o = new Origin()
  printfn "%d" o.X
  printfn "%d" (guarded false)
  printfn "%d" (guarded true)
  printfn "%d" (counted ())
  printfn "%s %s %s" (sizeOf [||]) (sizeOf [| |]) (sizeOf [| 1 |])
  printfn "%b %b" (isEmpty []) (isEmpty [ 1 ])
  let none: float list = []
  printfn "%.1f %d" (List.sum none) (Array.length [||])
  begin end
  0
