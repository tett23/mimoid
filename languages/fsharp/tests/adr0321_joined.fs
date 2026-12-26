module Main
let s = "aé😀b"
[<EntryPoint>]
let main _ =
    printfn "%c%c" s.[2] s.[3]
    printf "%c" s.[2]
    printf ""
    printf "%c" s.[3]
    printfn "|"
    printf "%c" s.[2]
    printf "%c" s.[2]
    printf "%c" s.[3]
    printf "%c" s.[2]
    printfn "x"
    for c in "日本語😀" do printf "%c" c
    printfn ""
    printf "end%c" s.[2]
    0
