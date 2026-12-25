module Main

let bump a = a + 1

let bits () =
  printfn "%b" (6 &&& 3 = 2)
  printfn "%d" (1 ||| 6 &&& 3)
  printfn "%d" (1 <<< 2 + 1)
  printfn "%d" (1 ||| 2 <<< 2)
  printfn "%d" (6 ^^^ 3 ||| 8)
  printfn "%b" (8 ||| 6 ^^^ 3 = 13)
  printfn "%d" (~~~5)
  printfn "%d" (-17 >>> 2)
  printfn "%d" (1 <<< 31)
  printfn "%d" (1 <<< 33)
  printfn "%d" (3 <<< 31)
  printfn "%d" (1L <<< 40)
  printfn "%d" (1L <<< 65)
  printfn "%d" (~~~0uy)
  printfn "%d" (200uy <<< 1)
  printfn "%d" (200uy >>> 3)
  printfn "%d" (100y <<< 1)
  printfn "%d" (~~~1us)
  printfn "%d" (0xFFFFFFFFu >>> 28)
  printfn "%d" (0x80000001u <<< 1)
  printfn "%d" (List.fold (|||) 0 [ 1; 2; 4 ])
  printfn "%d" (List.fold (^^^) 5 [ 1; 4 ])

let powers () =
  let x = 3.0
  printfn "%g" (-x ** 2.0)
  printfn "%g" (- x ** 2.0)
  printfn "%g" (-3.0 ** 2.0)
  printfn "%g" (2.0 ** 3.0 ** 2.0)
  printfn "%g" (2.0 * x ** 2.0)
  printfn "%g" (2.0 ** -2.0)
  printfn "%g" (2.0 ** 0.5)
  printfn "%b" (2.0 ** 1023.0 = 8.98846567431158e307)
  printfn "%b" (2.0 ** -1074.0 > 0.0)
  printfn "%b" (2.0 ** -1076.0 = 0.0)
  printfn "%b" (2.0 ** 1024.0 = 1.0 / 0.0)
  printfn "%b" (0.1 ** 3.0 = 0.0010000000000000002)
  printfn "%g" ((-2.0) ** 3.0)
  printfn "%b" ((-8.0) ** 0.5 = (-8.0) ** 0.5)
  printfn "%g" (0.0 ** 0.0)
  printfn "%g" (1.0 ** (0.0 / 0.0))
  printfn "%b" (0.0 ** -1.0 = 1.0 / 0.0)
  printfn "%g" (List.fold ( ** ) 2.0 [ 3.0; 2.0 ])

let before = 10 - 3

let (.||) a b = a + b * 10
let (|>>) x f = f x
let (+.) a b = a - b
let (<+>) a b = a * 2 + b
let (+/) a b = a * 100 + b
let ( *. ) a b = a * 10 + b
let (!!) a = a * 7
let (~%) a = a + 1000
let (>=>) f g = fun x -> g (f x)

let defined () =
  printfn "%d" (1 .|| 2 |>> bump)
  printfn "%d" (2 |>> bump .|| 1)
  printfn "%b" (1 .|| 2 = 21 && true)
  printfn "%d" (9 +. 2 * 3)
  printfn "%d" (1 <+> 2 <+> 3)
  printfn "%d" (3 +/ 4)
  printfn "%d" (3 *. 4)
  printfn "%d" (!!6)
  printfn "%d" (%5)
  printfn "%d" ((bump >=> bump) 1)
  printfn "%d" (List.fold (<+>) 0 [ 1; 2; 3 ])

let shadowed () =
  let (+) a b = a - b + 100
  let (-) a b = a * b
  printfn "%d" (10 + 3)
  printfn "%d" (10 - 3)

let (-) a b = a * 1000 + b

type Vector =
  { X: int; Y: int }
  static member (+) (a: Vector, b: Vector) = { X = a.X + b.X; Y = a.Y + b.Y }
  static member (*) (a: Vector, k: int) = { X = a.X * k; Y = a.Y * k }
  static member (~-) (a: Vector) = { X = 0 + a.Y; Y = 0 + a.X }

let members () =
  let a = { X = 1; Y = 2 }
  let b = { X = 10; Y = 20 }
  let c = a + b + a * 3
  printfn "%d %d" c.X c.Y
  let d = -c
  printfn "%d %d" d.X d.Y

[<EntryPoint>]
let main _ =
  bits ()
  powers ()
  defined ()
  shadowed ()
  members ()
  printfn "%d" before
  printfn "%d" (2 - 3)
  0
