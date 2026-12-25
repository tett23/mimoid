module Main
[<EntryPoint>]
let main _ =
    printfn "%d %d" (if "😀" < "｡" then 1 else 0) (if "b" < "a" then 1 else 0)
    printfn "%d %d %d" (compare "é" "z") (compare "" "é") (compare "日本" "日本語")
    printfn "%d %d %d" (compare "日" "日本") (compare "日本語" "日本") (compare "日" "日")
    printfn "%d %d" (compare "本" "日") (compare 'é' 'z')
    printfn "%A" (List.sort [ "語"; "｡"; "日本"; "😀"; "é"; "日"; "z"; "" ])
    printfn "%A" (Map.toList (Map.ofList [ "本", 1; "日", 2; "a", 3 ]))
    printfn "%s %s" (max "日" "本") (min "é" "z")
    0
