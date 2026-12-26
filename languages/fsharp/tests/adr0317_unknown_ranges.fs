module Main
let inline f a b = [a .. b]
let inline g a s b = [a .. s .. b]
let h a b = [a .. b]
let inline s a b = seq { a .. b }
let inline each a b = for x in a .. b do printf "item "
let inline arr a b = [| a .. b |]
[<EntryPoint>]
let main _ =
    printfn "%A" (f 1 3)
    printfn "%A" (f 1.5 3.5)
    printfn "%A" (g 5 -2 1)
    printfn "%A" (g 0.0 0.5 1.0)
    printfn "%A" (h 1 3)
    printfn "%A" (List.ofSeq (s 1 3))
    printfn "%A" (List.ofSeq (s 1.5 3.5))
    each 1 3
    each 1.5 2.5
    printfn ""
    printfn "%A" (arr 2 4)
    printfn "%A" (f 'a' 'c')
    printfn "%A" (f 3 1)
    0
