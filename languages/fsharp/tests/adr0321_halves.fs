module Main
let s = "aé😀b"
let half = s.[2..2]
[<EntryPoint>]
let main _ =
    printfn "%d %d %d" half.Length (int half.[0]) s.[3..3].Length
    printfn "%b %b" (half + s.[3..3] = "😀") (half = "\ud83d")
    printfn "%d" "\ud83d".Length
    printfn "%s %s|%s" half s.[3..3] (s.[3..3] + half)
    printfn "%c" s.[2]
    printfn "%s" (half + s.[3..])
    printfn "%d" (String.length (half + half + s.[3..3]))
    printfn "%s" (half + half + s.[3..3])
    0
