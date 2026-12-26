module Main
let src n = seq { for i in 1 .. n do printf "<%d>" i; yield i }
let same (name: string) (a: seq<int>) (b: seq<int>) = printfn "%s %b %A" name (a = b) a
[<EntryPoint>]
let main _ =
    let outer = seq { for i in 1 .. 6 do printf "(%d)" i; yield src i }
    printfn "%A" outer
    printfn "%A" (seq { try yield 1; yield 2 finally printf "end " })
    printfn "%A" (seq { try yield! [1 .. 9] finally printf "end " })
    printfn "%A" [src 1; src 2]
    printfn "%A" (src 1, src 2)
    printfn "%A" (seq { yield 1; failwith "x" } |> fun s -> try sprintf "%A" s with e -> e.Message)
    same "empty" Seq.empty Seq.empty
    same "ofList" (Seq.ofList [1]) (Seq.ofList [1])
    same "ofArray" (Seq.ofArray [| 1 |]) (Seq.ofArray [| 1 |])
    same "Array.toSeq" (Array.toSeq [| 1 |]) (Array.toSeq [| 1 |])
    same "List.toSeq" (List.toSeq [1]) (List.toSeq [1])
    same "seq" (seq [1]) (seq [1])
    same "seq array" (seq [| 1 |]) (seq [| 1 |])
    same "range" (seq { 1 .. 2 }) (seq { 1 .. 2 })
    same "singleton" (Seq.singleton 1) (Seq.singleton 1)
    same "init" (Seq.init 1 id) (Seq.init 1 id)
    same "init 0" (Seq.init 0 id) (Seq.init 0 id)
    same "Set.toSeq" (Set.toSeq (Set.ofList [1])) (Set.toSeq (Set.ofList [1]))
    same "append" (Seq.append [] [1]) (Seq.append [] [1])
    same "yield!" (seq { yield! [1] }) (seq { yield! [1] })
    same "delay" (Seq.delay (fun () -> Seq.ofList [1])) (Seq.delay (fun () -> Seq.ofList [1]))
    same "readonly" (Seq.readonly [1]) (Seq.readonly [1])
    same "cast" (Seq.cast [1]) (Seq.cast [1])
    same "cache" (Seq.cache [1]) (Seq.cache [1])
    same "rev" (Seq.rev [1]) (Seq.rev [1])
    same "sort" (Seq.sort [1]) (Seq.sort [1])
    same "concat" (Seq.concat [[1]]) (Seq.concat [[1]])
    same "values" (Seq.replicate 1 1) (Seq.replicate 1 1)
    printfn "%A" (Map.toSeq (Map.ofList [1, "a"]))
    printfn "%A" (Seq.windowed 2 [1; 2; 3])
    printfn "%A" (Seq.chunkBySize 2 [1; 2; 3])
    printfn "%A" (Seq.pairwise [1; 2; 3])
    printfn "%A" (Seq.groupBy (fun x -> x % 2) [1; 2; 3])
    printfn "%A" (Seq.indexed ["a"])
    printfn "%A" (Seq.unfold (fun i -> if i > 3 then None else Some (i, i + 1)) 1)
    printfn "%A" (Seq.empty: seq<unit>)
    printfn "%A" (Seq.map (fun i -> if i = 1 then None else Some i) [1; 2])
    printfn "%A" (Seq.map (fun i -> ()) [1; 2])
    0
