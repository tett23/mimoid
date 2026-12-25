module Main

let mutable log = 0

let note (s: string) =
    log <- log + 1
    printfn "%d %s" log s
    log

let a = note "a"
do note "do" |> ignore
let c = note "c"
let unused = note "unused"
printfn "plain %d" (a + c)

if a = 1 then
    printfn "if"
else
    printfn "else"

for i in 1 .. 2 do
    printfn "for %d" i

let mutable n = 2

while n > 0 do
    printfn "while %d" n
    n <- n - 1

1 + a
note "dropped"
match c with
| 3 -> printfn "three"
| _ -> printfn "other"

module Inner =
    printfn "in the module"
    let x = note "x"

    module Deep =
        printfn "deep %d" x
        let y = note "y"

    note "after deep" |> ignore

let (d, e) = (printfn "pair"; note "d", "e")
printfn "%d %s" d e
let _ = note "wild"
let () = printfn "unit"
let [ f; g ] = [ note "f"; note "g" ]
let first, (second, Third) = 1, (Inner.x, Inner.Deep.y)
let (Some z) = Some(note "some")
printfn "%d %d %d %d %d %d" f g first second Third z
let mutable (p, q) = 1, 2
p <- p + q
printfn "%d %d" p q
let (r: int, s: string) = note "r", "s"
printfn "%d %s" r s
let { contents = held } = ref (note "held")
printfn "%d" held
let whole as same = note "as"
printfn "%d %d" whole same
let show = fun () -> printfn "%d %d %d" d n log
show ()

[<EntryPoint>]
let main _ =
    show ()
    printfn "main %d %s %d" (d + p) e Inner.Deep.y
    0
