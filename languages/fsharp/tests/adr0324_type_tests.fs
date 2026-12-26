module Main
type Shape =
    | Dot
    | Line of int
type Shape<'T> =
    | Dot
    | Line of 'T * int
type Box = { A: int }
type Box<'T> = { B: 'T }
type Cell(x: int) =
    member _.X = x
type Cell<'T>(x: 'T) =
    member _.X = x
let show (x: obj) =
    match x with
    | :? Shape -> "Shape"
    | :? Shape<int> as s -> (match s with Line (a, b) -> sprintf "Shape<int>.Line %d %d" a b | Dot -> "Shape<int>.Dot")
    | :? Shape<string> as s -> (match s with Line (a, b) -> sprintf "Shape<string>.Line %s %d" a b | Dot -> "Shape<string>.Dot")
    | :? Box as b -> sprintf "Box %d" b.A
    | :? Box<int> as b -> sprintf "Box<int> %d" b.B
    | :? Box<string> as b -> sprintf "Box<string> %s" b.B
    | :? Cell as c -> sprintf "Cell %d" c.X
    | :? Cell<int> as c -> sprintf "Cell<int> %d" c.X
    | :? Cell<string> as c -> sprintf "Cell<string> %s" c.X
    | _ -> "other"
[<EntryPoint>]
let main _ =
    let plain: Shape = Shape.Line 1
    let ints: Shape<int> = Line (1, 2)
    let texts: Shape<string> = Line ("a", 2)
    let dot: Shape<int> = Dot
    let other: Shape<bool> = Dot
    let values = [ box plain; box ints; box texts; box dot; box other ]
    for v in values do printfn "%s" (show v)
    for v in [ box { A = 1 }; box { B = 2 }; box { B = "b" }; box { B = 'c' } ] do printfn "%s" (show v)
    for v in [ box (Cell 1); box (Cell<int> 2); box (Cell<string> "c"); box (Cell<bool> true) ] do printfn "%s" (show v)
    printfn "%b %b" (box plain :? Shape) (box plain :? Shape<int>)
    printfn "%b %b" (box ints :? Shape) (box ints :? Shape<int>)
    try printfn "%A" (box { A = 1 } :?> Box<int>) with e -> printfn "%s" e.Message
    0
