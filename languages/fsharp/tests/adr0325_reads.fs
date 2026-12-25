module Main
open One
printfn "main starts"
printfn "%d" (f ())
printfn "%d" (Never.twice 4)
printfn "%d" (Two.Inner.only ())
printfn "%d" (g ())
printfn "%d" Two.low
printfn "%d %d" Two.high Two.Inner.value
printfn "%d" (g ())
