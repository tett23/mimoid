module Main
let attempt name (f: unit -> int) =
    try
        printfn "%s %d" name (f ())
    with
    | Failure m -> printfn "%s failed: %s" name m
    | :? System.TypeInitializationException -> printfn "%s has no values" name
attempt "boom" (fun () -> Bad.boom)
attempt "boom" (fun () -> Bad.boom)
attempt "before" (fun () -> (Bad.before).[0])
attempt "after" (fun () -> (Bad.after).[0])
attempt "plain" (fun () -> Bad.plain ())
attempt "worse" (fun () -> Worse.value)
attempt "worse" (fun () -> Worse.value)
let (a, 2) = (1, 3)
printfn "not reached %d" a
