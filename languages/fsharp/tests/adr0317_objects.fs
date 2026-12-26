module Main
type E = | A = 1
type U = R | G of int
type One = One of int
type S2 = P | Q | Z
type C() =
    member _.Y = 1
type GC<'a>(x: 'a) =
    member _.X = x
[<AllowNullLiteral>]
type N() =
    member _.X = 1
type R = { O: obj; M: int }
type Case = Case of obj * int | Two of obj
let show (x: obj) =
    match x with
    | null -> "null"
    | :? int as i -> "int " + string i
    | :? string as s -> s
    | :? (int option) as o -> (match o with Some i -> "some" | None -> "none")
    | :? (int[]) as a -> "int[] " + string (Array.length a)
    | :? (string[]) -> "string[]"
    | :? GC<int> as g -> "GC<int> " + string g.X
    | :? GC<string> as g -> "GC<string> " + g.X
    | :? N -> "N"
    | :? (obj list) as l -> "objs " + string (List.length l)
    | _ -> "?"
let att name f = try printfn "%s %s" name (f ()) with e -> printfn "%s: %s" name e.Message
[<EntryPoint>]
let main _ =
    let xs: obj list = [1; "a"; 'c']
    printfn "%A" (List.map show [box 1; "b"])
    printfn "%A" (List.map show xs)
    1 |> show |> printfn "%s"
    "q" |> show |> printfn "%s"
    let g = show << (fun (x: int) -> box x)
    printfn "%s" (g 4)
    let a: obj[] = [| 1; "x" |]
    a.[0] <- "z"
    printfn "%s %s" (show a.[0]) (show a.[1])
    let mutable m: obj = null
    printfn "%s" (show m)
    m <- 5
    printfn "%s" (show m)
    match m with
    | :? int as i when i > 4 -> printfn "big"
    | _ -> printfn "small"
    match m, box "s" with
    | (:? int as i), (:? string as s) -> printfn "%d %s" i s
    | _ -> ()
    match box 3 with
    | (:? int | :? string) as x -> printfn "%s" (show x)
    | _ -> ()
    printfn "%s %s" (show { O = 1; M = 2 }.O) (show { O = null; M = 2 }.O)
    (match Case (1, 2), Two "t" with
     | Case (o, _), Two t -> printfn "%s %s" (show o) (show t)
     | _ -> ())
    printfn "%s" (show (if m = null then "nil" :> obj else box 9))
    printfn "%b %b %b %b" (m = null) (m <> null) (box 0 = null) (box (null: string) = null)
    printfn "%b %b" (box (None: int option) :? (int option)) (box () :? unit)
    printfn "%s" (match box (Some 1) with :? (string option) -> "a" | :? (int option) -> "b" | _ -> "no")
    printfn "%s %s %s" (show (GC 1)) (show (GC "g")) (show (N()))
    printfn "%s %s" (show (box (null: N))) (show [| 1 |])
    printfn "%s" (show xs)
    printfn "%b %b" (box 1 :? int) (box E.A :? int)
    att "int" (fun () -> string (unbox<int> (box 3)))
    att "int2" (fun () -> let i: int = unbox (box 3) in string i)
    att "int as string" (fun () -> (box 1 :?> string))
    att "downcast" (fun () -> let s: string = downcast (box "d") in s)
    att "upcast" (fun () -> let o: obj = upcast "u" in show o)
    att "enum as int" (fun () -> string (box E.A :?> int))
    att "enum as int64" (fun () -> string (box E.A :?> int64))
    att "int as enum" (fun () -> string (int (box 1 :?> E)))
    att "null as int" (fun () -> string (unbox<int> null))
    att "null as option" (fun () -> show ((null: obj) :?> int option))
    att "string list" (fun () -> string (List.length (box ["a"] :?> int list)))
    att "One" (fun () -> (box (One 1) :?> string))
    att "S2" (fun () -> (box Q :?> string))
    att "C" (fun () -> (box (C()) :?> string))
    att "int as C" (fun () -> string (box 1 :?> C).Y)
    att "C as C" (fun () -> string (box (C()) :?> C).Y)
    att "tuple8" (fun () -> (box (1, 2, 3, 4, 5, 6, 7, 8) :?> string))
    att "failure" (fun () -> (box (Failure "a") :?> string))
    att "voption" (fun () -> (box (ValueSome 1) :?> string))
    printfn "%A" (List.map box [1; 2] |> List.map unbox<int>)
    printfn "%A" ([1; 2] |> List.map box |> List.map show)
    let boxed = List.map (fun (x: int) -> box x) [1; 2]
    printfn "%d" (boxed |> List.sumBy (fun o -> match o with :? int as i -> i | _ -> 0))
    printfn "%d" (List.sum [ for o in xs do match o with :? int as i -> yield i | _ -> yield 10 ])
    0
