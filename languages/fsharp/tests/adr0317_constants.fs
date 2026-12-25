module Main
let show (x: float) = printfn "%s|%A|%f|%g" (string x) x x x
let limit = infinity
[<EntryPoint>]
let main _ =
    show nan; show infinity; show -infinity; show limit; show -nan
    printfn "%f %f %f" (nan ** 0.0) (1.0 ** nan) (-1.0 ** infinity)
    printfn "%b %b %b" (nan = nan) (nan < 1.0) (infinity > 1e308)
    printfn "%A" (List.min [ infinity; 2.0 ])
    printfn "%d" (try List.length [ 1.0 .. nan .. 3.0 ] with e -> printfn "%s" e.Message; -1)
    let nan = 3
    printfn "%d" nan
    printfn "%f" Operators.infinity
    printfn "%A" [ nan; 4 ]
    printfn "%s" (match infinity with | 1.0 -> "one" | x when x = infinity -> "inf" | _ -> "other")
    0
