module Main
let kind (x: obj) =
    match x with
    | :? int as i -> "int " + string i
    | :? seq<int> as s -> "ints " + string (Seq.length s)
    | :? seq<string> as s -> "strings " + string (Seq.length s)
    | :? seq<char> as s -> "chars " + string (Seq.length s)
    | _ -> "other"
[<EntryPoint>]
let main _ =
    let values: obj list = [ 1; [1; 2]; [| 1 |]; Set.ofList [1; 2; 3]; ["a"]; [| "a"; "b" |]; "abc"; ['c']; [1.5]; Some 1; [| 1u |] ]
    for v in values do printfn "%s" (kind v)
    let s: seq<int> = Seq.map (fun x -> x + 1) [1; 2]
    printfn "%s" (kind s)
    printfn "%d" (Seq.sum (box [3; 4] :?> seq<int>))
    try printfn "%d" (Seq.sum (box 1 :?> seq<int>)) with e -> printfn "%s" e.Message
    0
