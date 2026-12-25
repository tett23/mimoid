module Main

type Suit =
  | Clubs
  | Hearts of int

let showPairs (m: Map<int, string>) =
  printfn "%s" (String.concat "," (List.map (fun (k, v) -> string k + v) (Map.toList m)))

let showItems (s: Set<int>) =
  printfn "%s" (String.concat "," (List.map string (Set.toList s)))

[<EntryPoint>]
let main _ =
  let m = Map.ofList [ (3, "c"); (1, "a"); (2, "b"); (1, "z") ]
  showPairs m
  showPairs (Map.add 2 "y" m)
  showPairs (Map.add 0 "o" m)
  showPairs (Map.remove 2 m)
  showPairs (Map.remove 9 m)
  showPairs (Map.map (fun k v -> v + string k) m)
  showPairs (Map.filter (fun k _ -> k <> 2) m)
  showPairs (Map.change 2 (fun _ -> None) m)
  showPairs (Map.change 5 (fun _ -> Some "e") m)
  printfn "%s" (Map.fold (fun acc k v -> acc + string k + v) "" m)
  Map.iter (fun k v -> printfn "%d%s" k v) m
  printfn "%s" (Map.find 1 m)
  printfn "%s" (defaultArg (Map.tryFind 7 m) "none")
  printfn "%b %b" (Map.containsKey 3 m) (Map.containsKey 4 m)
  let words = Map.empty |> Map.add "pear" 1 |> Map.add "apple" 2 |> Map.add ("pe" + "ar") 3
  printfn "%d %d" (Map.count words) (Map.find "pear" words)
  printfn "%A" words
  printfn "%s" (string words)
  printfn "%A" m
  printfn "%O" m
  printfn "%A" (Map.ofList [ (1, 1); (2, 2); (3, 3); (4, 4) ])
  printfn "%O" (Map.ofList [ (1, 1); (2, 2); (3, 3); (4, 4) ])
  let s = Set.ofList [ 3; 1; 2; 3 ]
  showItems s
  showItems (Set.add 0 s)
  showItems (Set.remove 2 s)
  showItems (Set.map (fun x -> -x) s)
  showItems (Set.filter (fun x -> x > 1) s)
  let t = Set.ofList [ 5; 2 ]
  showItems (Set.union s t)
  showItems (Set.intersect s t)
  showItems (Set.difference s t)
  showItems (Set.unionMany [ t; s; Set.singleton 4 ])
  printfn "%b %b" (Set.isSubset (Set.singleton 2) s) (Set.isSuperset t s)
  printfn "%d %d" (Set.minElement s) (Set.maxElement s)
  printfn "%A" (Set.ofList [ 10; 9; 8; 7; 6; 5; 4; 3; 2; 1 ])
  printfn "%A" (Set.ofList [ 'b'; 'a' ])
  printfn "%A" (Set.ofList [ 1.5; -2.0 ])
  printfn "%s" (string (Set.ofList [ true; false ]))
  printfn "%A" (Set.ofList [ 2L; 1L ])
  printfn "%b" (Set.ofList [ 1; 2 ] = Set.ofList [ 2; 1 ])
  printfn "%b" (Map.ofList [ (1, "a"); (2, "b") ] = Map.ofList [ (2, "b"); (1, "a") ])
  printfn "%b" (Map.ofList [ (1, "a") ] = Map.ofList [ (1, "b") ])
  printfn "%d" (compare (Set.ofList [ 1; 3 ]) (Set.ofList [ 2 ]))
  printfn "%b" (Map.ofList [ (1, "b") ] > Map.ofList [ (1, "a"); (2, "a") ])
  printfn "%b" (Set.contains (Set.ofList [ 2; 1 ]) (Set.ofList [ Set.ofList [ 1; 2 ]; Set.empty ]))
  let nested = Map.ofList [ ("k", Map.ofList [ (2, "x") ]) ]
  showPairs (Map.find "k" nested)
  printfn "%b" (Map.containsKey (Hearts 2) (Map.ofList [ (Hearts 2, 1); (Clubs, 2) ]))
  0
