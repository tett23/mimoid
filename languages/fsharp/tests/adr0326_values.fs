module Main

let mutable runs = 0
let made<'T> : 'T list =
    runs <- runs + 1
    printfn "made %d" runs
    []
let none<'T> = List.empty<'T>
let kept: int list = made<int>
let size<'T> = 3
let cell<'T> = ref ([]: 'T list)

module Inner =
    let empty<'a, 'b> : ('a * 'b) list = []
    let (first: int), second = 1, 2

[<EntryPoint>]
let main _ =
    printfn "start"
    printfn "%d %d" (1 :: made).Length ("a" :: made<string>).Length
    printfn "%d %d" (List.length kept) (List.length kept)
    printfn "%d" (List.length (5 :: none))
    printfn "%A" ((1, "a") :: Inner.empty<int, string>)
    printfn "%d" (size<string> + size<int>)
    (cell<int>).Value <- [ 1 ]
    printfn "%d" (cell<int>).Value.Length
    0
