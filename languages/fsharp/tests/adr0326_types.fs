module Main

let swap<'a, 'b> (x: 'a) (y: 'b) : 'b * 'a = (y, x)
let count<'T> (xs: 'T list) = List.length xs
let nothing<'a, 'b> (n: int) : 'a list * 'b list = ([], [])
let plain x = [ x ]
let keep<'T> (x: 'T) : 'T option = Some x

type Pairs =
    static member Empty<'a, 'b>() : ('a * 'b) list = []

[<EntryPoint>]
let main _ =
    printfn "%A" (swap<int, string> 1 "a")
    printfn "%A" (swap<_, string> 2 "b")
    printfn "%A" (swap<_, _> 'c' 2.5)
    printfn "%d" (count<string> [])
    let (a, b) = nothing<int, string> 1
    printfn "%A %A" (1 :: a) ("s" :: b)
    printfn "%A" (plain<int> 3)
    printfn "%A" ((1, "x") :: Pairs.Empty<int, string>())
    printfn "%A %A" (keep<int option> None) (keep<int64> 3L)
    0
