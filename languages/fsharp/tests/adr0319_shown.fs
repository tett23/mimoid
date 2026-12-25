module Main
type R = { S: seq<int>; N: int }
type U = Case of seq<int> * int
let src n = seq { for i in 1 .. n do printf "<%d>" i; yield i }
[<EntryPoint>]
let main _ =
    printfn "%A" (seq { 1 .. 10 })
    printfn "%A" (src 2)
    printfn "%A" (src 4)
    printfn "%A" (src 5)
    printfn "%A" (src 10)
    printfn "%A" Seq.empty<int>
    printfn "%A" (seq [1; 2])
    let list: seq<int> = [1; 2]
    let array: seq<int> = [| 1; 2 |]
    let set: seq<int> = Set.ofList [2; 1]
    let text: seq<char> = "abc"
    printfn "%A %A %A %A" list array set text
    printfn "%A" [Some list; Some array; Some set; None]
    printfn "%A" (Set.ofList [3; 4] |> seq, seq (Set.ofList [5]), Set.ofList [5] :> seq<int>)
    printfn "%A" (Seq.map (fun i -> string (i + 0)) [1; 2])
    printfn "%A" (Seq.map (fun i -> [i; i]) [1; 2])
    printfn "%A" (Seq.map (fun i -> Seq.init i id) [1; 2; 6])
    printfn "%A" (Map.ofList [1, "a"])
    printfn "%A" [Seq.map id [1; 2]; seq [3]]
    printfn "%A" [| Seq.map id [1; 2] |]
    printfn "%A" (Some (Seq.map id [1; 2]))
    printfn "%A" (Seq.map id [1; 2], 3)
    printfn "%A" { S = Seq.map id [1; 2]; N = 1 }
    printfn "%A" { S = [1; 2]; N = 1 }
    printfn "%A" (Case (Seq.map id [1 .. 9], 1))
    printfn "%A" (Seq.map (fun i -> { S = [i]; N = i }) [1; 2])
    printfn "%A" (Seq.map (fun i -> String.replicate 15 "x") [1; 2; 3; 4])
    printfn "%A" (Seq.map (fun i -> String.replicate 14 "x") [1; 2; 3; 4])
    printfn "%A" (Seq.map (fun i -> i, "a") [1; 2])
    let a: seq<int> = [1; 2]
    let b: seq<int> = [1; 2]
    printfn "%b %b" (a = b) (a <> b)
    let c: seq<int> = [| 1; 2 |]
    let d: seq<int> = [| 1; 2 |]
    printfn "%b %b" (c = d) (a = c)
    let s = src 2
    let t = src 2
    printfn "%b %b %b %b" (s = s) (s = t) (s = a) (a = s)
    let e: seq<char> = "ab"
    let f: seq<char> = "ab"
    let g: seq<char> = ['a'; 'b']
    printfn "%b %b" (e = f) (e = g)
    let h: seq<int> = Set.ofList [1; 2]
    let i: seq<int> = Set.ofList [2; 1]
    printfn "%b %b" (h = i) (h = a)
    printfn "%b" ({ S = [1]; N = 1 } = { S = [1]; N = 1 })
    printfn "%b" (Some a = Some b)
    printfn "%b" ([a; c] = [b; d])
    let n: seq<seq<int>> = [ [1]; [2] ]
    let m: seq<seq<int>> = [ [1]; [2] ]
    printfn "%b" (n = m)
    printfn "%A" (Seq.toList (Seq.distinct [a; b; c; d; s; s]) |> List.length)
    printfn "%b" (List.contains b [c; a])
    0
