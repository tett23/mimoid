module Main

type Color =
  | Red
  | Green of int
  | Blue of int * string

type Point = { X: int; Y: float }

type Node =
  { Name: string
    Next: Node option
    Where: Point }

type Single = { Only: int list }

[<EntryPoint>]
let main _ =
  printfn "%A|%A|%A|%A" true 'a' "b" ()
  printfn "%O|%O|%O|%O" true 'a' "b" ()
  printfn "[%s|%s|%s]" (string false) (string 'z') (string ())
  printfn "%A|%A|%A|%A" 1 2L 3uy (-4s)
  printfn "%A|%s" 18446744073709551615UL (string 18446744073709551615UL)
  printfn "[%5O|%-6O]" true 'a'
  let none: int option = None
  printfn "%A|%A" (Some 1) none
  printfn "%O|%O|[%s]" (Some 1) none (string none)
  printfn "%A|%A" (Some(Some(-1))) (Some(1, "x"))
  let numbers: int list = []
  let texts: string[] = [||]
  printfn "%A|%A|%A" [ 1; 2 ] numbers [ [ 1.5 ]; [] ]
  printfn "%O|%s|%O" [ 1; 2; 3 ] (string [ "a"; "b"; "c"; "d" ]) numbers
  printfn "%s" (string [ Some true; None ])
  printfn "%A|%A" [| 'a'; 'b' |] texts
  printfn "%s|%O" (string [| 1 |]) [| texts |]
  printfn "%A|%O|%O" (1, true, 'c') (1, true, 'c') (none, 2)
  printfn "%A|%A|%A" Red (Green 3) (Blue(4, "d"))
  printfn "%A" [ Some(Green 3); None; Some Red ]
  printfn "%O|%s" (Green 3) (string Red)
  let p = { X = 1; Y = 2.0 }
  printfn "%A" p
  printfn "%s" (string [ p; p ])
  printfn "p = %A" (Some p)
  printfn "%A" { Name = "n"; Next = Some { Name = "m"; Next = None; Where = p }; Where = p }
  printfn "%A" { Only = [ 1; 2 ] }
  let right: Result<int, string> = Ok 1
  let wrong: Result<int, string> = Error "e"
  printfn "%A|%A" right wrong
  let nothing: int voption = ValueNone
  printfn "%A|%O|%O" (ValueSome 1) (ValueSome 1) nothing
  printfn "%A" (Map.ofList [ (1, None); (2, Some 3) ])
  printfn "%A" (Some(Set.ofList [ [ 2 ]; [ 1 ] ]))
  printfn "%O" (Set.ofList [ [ 2 ]; [ 1 ] ])
  printfn "%s" (String.concat "," (List.map string [ true; false ]))
  List.iter (printfn "%d") [ 1; 2 ]
  3 |> printfn "%d"
  Some 4 |> printfn "%A"
  [ true; false ] |> List.map (sprintf "%A") |> String.concat "," |> printfn "%s"
  List.iter (printfn "%s=%.1f" "x") [ 1.5 ]
  let pair = sprintf "%d-%s"
  printfn "%s" (pair 1 "a")
  List.iter (printfn "%*d" 4) [ 7 ]
  0
