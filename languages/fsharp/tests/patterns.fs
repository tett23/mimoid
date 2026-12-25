module Main

type Shape(size: int) =
  member _.Size = size

[<Literal>]
let Half = 0.5

[<Literal>]
let Tenth = 0.1f

let number x =
  match x with
  | 1.5 -> "a"
  | -2.0 -> "b"
  | Half -> "half"
  | 0.0 -> "zero"
  | _ -> "other"

let single x =
  match x with
  | Tenth -> 1
  | 2.5f -> 2
  | _ -> 3

let items xs =
  match xs with
  | [||] -> "none"
  | [| 1 |] -> "one"
  | [| a; b |] when a > b -> sprintf "%d" (a - b)
  | [| _; 2 |] -> "two"
  | _ -> "many"

let second xs =
  match xs with
  | [| "a"; w |] -> w
  | _ -> "-"

let both x =
  match x with
  | (1 | 2) & y -> y * 10
  | n -> n

let partial x =
  match x with
  | 1 -> 10

let size (s: Shape) =
  match s with
  | :? Shape as t -> t.Size

[<EntryPoint>]
let main _ =
  printfn "%s %s %s" (number 1.5) (number -2.0) (number 0.5)
  printfn "%s %s" (number -0.0) (number (0.0 / 0.0))
  printfn "%d %d" (single 0.1f) (single (0.1f + 0.1f))
  printfn "%d %d" (single (1.25f * 2.0f)) (single (float32 0.1))
  printfn "%s %s %s" (items [||]) (items [| 1 |]) (items [| 5; 3 |])
  printfn "%s %s %s" (items [| 1; 2 |]) (items [| 1; 2; 3 |]) (items [| 7 |])
  printfn "%s %s" (second [| "a"; "b" |]) (second [| "b"; "a" |])
  printfn "%d %d" (both 2) (both 5)
  printfn "%d" (try partial 2 with _ -> -1)
  printfn "%d" (try (try failwith "inner" with e when 1 > 2 -> 0) with _ -> 7)
  printfn "%d" (try failwith "all" with :? System.Exception -> 5)
  for Some x in [ Some 1; None; Some 3 ] do
    printfn "%d" x
  let shape = Shape 4
  let same = shape :> obj :?> Shape
  printfn "%d %d" (size shape) same.Size
  0
