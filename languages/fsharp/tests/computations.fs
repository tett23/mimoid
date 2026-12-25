module Main

type MaybeBuilder() =
  member _.Bind(x, f) =
    match x with
    | Some v -> f v
    | None -> None
  member _.Return(x) = Some x
  member _.Zero() = None

let maybe = MaybeBuilder()

let show (xs: int list) = printfn "%s" (String.concat "," (List.map string xs))

let squares n =
  [ let k = n + 1
    yield k
    if k > 2 then
      yield k * k
    else
      yield 0 ]

let withoutYield (n: int) =
  [ if n > 0 then
      n
    match n with
    | 0 -> ()
    | 1 -> 10
    | _ ->
      for i = 1 to 2 do
        n + i
    99 ]

let withStatement () =
  [ printfn "statement"
    yield 1
    yield! [ 2; 3 ]
    yield 4 ]

let implicitStatement () =
  [ printfn "implicit"
    for i = 1 to 2 do
      i
    printfn "again"
    8 ]

let half n =
  maybe {
    if n % 2 = 0 then
      return n / 2
  }

let add a b =
  maybe {
    match a with
    | Some x ->
      let! y = b
      return x + y
    | None -> return 0
  }

[<EntryPoint>]
let main _ =
  show [ for x in [ 1; 2; 3 ] -> x * x ]
  show [ for x in [ 1; 2; 3; 4 ] do if x % 2 = 0 then yield x ]
  show [ for x in 1 .. 3 do for y in x .. 3 do yield x * 10 + y ]
  show [ 1 .. 5 ]
  show [ 10 .. -3 .. 0 ]
  show [ 3 .. 1 ]
  show [ 1 .. 2 .. 4 ]
  show (squares 2)
  show (squares 1)
  show (withoutYield 0)
  show (withoutYield 1)
  show (withoutYield 5)
  show (withStatement ())
  show (implicitStatement ())
  show [ for x in [| 4; 5 |] -> x ]
  show [ for c in "ab" -> int c ]
  show (List.ofSeq (seq { 1 .. 3 }))
  printfn "%d" (Array.length [| for x in 1 .. 4 do if x <> 2 then x * x |])
  printfn "%d" ([| for x in 1 .. 4 -> x * x |].[2])
  for x in 1 .. 2 do
    printfn "%d" x
  for c in "c" do
    printfn "%d" (int c)
  printfn "%d" (defaultArg (half 4) -1)
  printfn "%d" (defaultArg (half 3) -1)
  printfn "%d" (defaultArg (add (Some 1) (Some 2)) -1)
  printfn "%d" (defaultArg (add (Some 1) None) -1)
  printfn "%d" (defaultArg (add None None) -1)
  printfn "%d" (try List.length [ for Some x in [ Some 1; None ] -> x ] with _ -> -1)
  printfn "%d" (try List.length [ 1 .. 0 .. 3 ] with _ -> -1)
  0
