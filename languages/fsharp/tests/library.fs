module Main

type Point = { X: int; Name: string }

let total xs = List.sum xs

let show (text: string list) = printfn "%s" (String.concat "," text)

let caught f =
  try
    f ()
  with _ ->
    -1

[<EntryPoint>]
let main _ =
  printfn "%.2f" (List.sum [ 0.5; 0.25; 1.0 ])
  printfn "%.2f" ([ 0.5; 0.25 ] |> List.sum)
  printfn "%.2f" (Array.sum [| 1.5; 2.5 |])
  printfn "%.2f" (Seq.sum [ 1.5; 3.5 ])
  printfn "%.2f" (List.sumBy (fun x -> x * 0.5) [ 1.0; 2.0 ])
  printfn "%.2f" ([| 1; 2 |] |> Array.sumBy (fun x -> float x + 0.5))
  printfn "%.1f" (List.sum ([]: float list))
  printfn "%d" (List.sum [ 1; 2; 3 ])
  printfn "%d" (total [ 4; 5 ])
  printfn "%d" (List.sumBy (fun p -> p.X) [ { X = 1; Name = "a" }; { X = 2; Name = "b" } ])
  printfn "%d" (List.sum [ 2147483647L; 1L ])
  printfn "%d" (caught (fun () -> List.sum [ 2147483647; 1 ]))
  printfn "%d" (caught (fun () -> List.sum [ -2147483647; -2 ]))
  printfn "%.1f" (List.min [ 1.5; -2.5; 0.5 ])
  printfn "%.1f" (Array.max [| -1.5; -2.5 |])
  printfn "%.1f" (List.head (List.sort [ -1.5; -2.5; 3.0 ]))
  show (List.sort [ "pear"; "apple"; "fig" ])
  show (List.sortDescending [ "pear"; "apple"; "fig" ])
  show (List.sortBy (fun s -> (String.length s, s)) [ "pear"; "fig"; "apple"; "date" ])
  show ([ "b"; "a"; "b" ] |> List.distinct |> List.sort)
  show (Array.toList (Array.sort [| "b"; "a" |]))
  printfn "%s" (List.max [ "a"; "c"; "b" ])
  printfn "%s" (List.maxBy (fun s -> float (String.length s)) [ "a"; "ccc"; "bb" ])
  printfn "%b" (List.contains "ab" [ "a" + "b" ])
  printfn "%b" (List.contains (1, "x") [ (1, "y"); (2, "x") ])
  printfn "%b" (Option.contains "ab" (Some("a" + "b")))
  printfn "%d" (List.length (List.distinctBy (fun p -> p.Name) [ { X = 1; Name = "a" }; { X = 2; Name = "a" } ]))
  printfn "%b" (Set.empty |> Set.add ("a" + "b") |> Set.contains "ab")
  0
