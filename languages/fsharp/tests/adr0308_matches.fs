module Main

type Shape =
  | Circle of int
  | Square of int

let g n =
  match n with
  | 1 -> 1

let area = function
  | Circle r -> r

let first (Some x) = x

let guarded n =
  match n with
  | n when n > 5 -> 1
  | n when n < 0 -> 2

let text n =
  match n with
  | 1 -> "one"

let said name (f: unit -> int) =
  let result =
    try string (f ())
    with
    | :? MatchFailureException -> "MatchFailure"
    | e -> e.Message
  printfn "%s: %s" name result

let inner () =
  try
    try g 3 with _ when 1 = 2 -> 1
  with _ -> 5

said "ok" (fun () -> g 1)
said "match" (fun () -> g 3)
said "function" (fun () -> area (Square 2))
said "parameter" (fun () -> first None)
said "guard" (fun () -> guarded 3)
said "let" (fun () -> let (Some x) = (None: int option) in x)
said "lambda" (fun () -> (fun (Some x) -> x) (None: int option))
said "list" (fun () -> let [ a; b ] = [ 1 ] in a + b)
said "unused" (fun () -> ignore (g 3); 1)
said "text" (fun () -> (text 2).Length)
printfn "%d" (try g 3 with _ -> 77)
printfn "%d" (inner ())
for Some x in [ Some 1; None; Some 3 ] do
  printfn "%d" x
printfn "%s" (try g 3 |> ignore; "none" with e -> e.Message)
try
  printfn "%d" (g 3)
  printfn "after"
finally
  printfn "fin"
