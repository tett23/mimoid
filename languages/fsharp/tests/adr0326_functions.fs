module Main

let twice<'T> (f: 'T -> 'T) (x: 'T) = f (f x)
let swap<'a, 'b> (x: 'a, y: 'b) : 'b * 'a = (y, x)
let rec last<'T> (xs: 'T list) : 'T =
    match xs with
    | [ x ] -> x
    | _ :: rest -> last<'T> rest
    | [] -> failwith "empty"
let inline first< ^T when ^T: (static member (+): ^T * ^T -> ^T)> (x: ^T) (_: ^T) : ^T = x
let private hidden<'T when 'T: equality> (x: 'T) (y: 'T) = x = y
let rec even<'T> (n: int) (x: 'T) : bool = if n = 0 then true else odd<'T> (n - 1) x
and odd<'T> (n: int) (x: 'T) : bool = if n = 0 then false else even<'T> (n - 1) x
let largest<'T when 'T: comparison> (xs: 'T list) = List.max xs
let pair<'a, 'b>(x: 'a) (y: 'b) = [ (x, y); (x, y) ]
let show<'T> (x: 'T) = [ x ]
// Uses of several types before and after the definition is generalized.
let rec describe<'T> (f: 'T -> string) (x: 'T) : string = "<" + f x + ">"
and texts () = describe<int> string 3 + describe<string> (fun s -> s + ".") "s" + describe (sprintf "%A") [ 1.5 ]
let rec depth<'T> (n: int) (f: 'T -> string) (x: 'T) : string =
    if n = 0 then f x else depth<'T list> (n - 1) (List.map f >> String.concat ";") [ x; x ]

type Tools() =
    member _.Id<'T>(x: 'T) = x
    member _.Both<'a, 'b>(x: 'a, y: 'b) = [ x ], [ y ]
    member this.Mixed() = sprintf "%A %A" (this.Both<int, string>(1, "a")) (this.Both(2.5, [ 'c' ]))
    static member Two<'T>(x: 'T) = [ x; x ]
    static member Same<'T when 'T: equality>(x: 'T, y: 'T) = x = y

type Box<'T>(value: 'T) =
    member _.Value = value
    member _.With<'U>(other: 'U) = (value, other)
    member _.Map<'U>(f: 'T -> 'U) = f value
    static member Make<'U>(x: 'T, y: 'U) = (y, x)

[<EntryPoint>]
let main _ =
    let tools = Tools()
    printfn "%d %s" (twice (fun x -> x * 3) 2) (twice<string> (fun s -> s + "!") "a")
    printfn "%A %A" (swap (1, "a")) (swap<int, string> (2, "b"))
    printfn "%d %s" (last [ 1; 2; 3 ]) (last<string> [ "x"; "y" ])
    printfn "%d %s %.1f" (first 1 2) (first "a" "b") (first<float> 1.5 2.0)
    printfn "%b %b" (hidden 1 1) (hidden<string> "a" "b")
    printfn "%b %b" (even<int> 4 0) (odd 4 "x")
    printfn "%d %s" (largest [ 1; 3; 2 ]) (largest<string> [ "a"; "c"; "b" ])
    printfn "%A" (pair<int, string> 1 "a")
    printfn "%s %s" (texts ()) (describe (sprintf "%A") (Some 2))
    printfn "%s" (depth 2 string 1)
    printfn "%d %s" (tools.Id<int> 3) (tools.Id "s")
    printfn "%A %A" (tools.Both(1, "x")) (tools.Both<string, float>("y", 1.0))
    printfn "%s" (tools.Mixed())
    printfn "%A %A" (Tools.Two<int> 3) (Tools.Two "t")
    printfn "%b %b" (Tools.Same(1, 2)) (Tools.Same<string>("a", "a"))
    let box = Box<int>(4)
    printfn "%s %s" (snd (box.With<string> "w")) (snd (box.With "v"))
    printfn "%s" (box.Map<string>(fun n -> string (n + 1)))
    printfn "%A" (Box<int>.Make<string>(1, "m"))
    let shown: string -> string list = show<string>
    printfn "%A %A" (shown "a") (show<int list> [])
    0
