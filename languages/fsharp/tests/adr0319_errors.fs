module Main
type R = { S: seq<int>; N: int }
let bad n = seq { for i in 1 .. n do yield i
                  failwith "bad\nthing" }
[<EntryPoint>]
let main _ =
    printfn "%A" (bad 2)
    printfn "%A" (bad 4)
    printfn "%A" (bad 5)
    printfn "a %A b" [bad 1]
    printfn "%A" { S = bad 1; N = 2 }
    printfn "%A" (Some (bad 1), 1)
    printfn "%A" (Seq.init 3 (fun i -> if i = 1 then invalidArg "p" "m" else i))
    printfn "%A" (Seq.init 6 (fun i -> printf "%d " i; i))
    printfn "%A" (Seq.map (fun i -> 10 / i) [1; 0])
    printfn "%A" (seq { yield 1; raise (System.InvalidOperationException "n") })
    0
