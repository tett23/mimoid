module Main
type E = | A = 1 | B = 2
type U = R | G of int
type G<'a> = { V: 'a }
type C() =
    member _.X = 1
type D() =
    inherit C()
exception X of int
type S = { Q: int }
let kind (x: obj) =
    match x with
    | null -> "null"
    | :? int as i -> sprintf "int %d" i
    | :? string as s -> "string " + s
    | :? float as f -> sprintf "float %f" f
    | :? float32 -> "float32"
    | :? bool as b -> sprintf "bool %b" b
    | :? char as c -> sprintf "char %c" c
    | :? int64 as l -> sprintf "int64 %d" l
    | :? uint32 -> "uint32"
    | :? byte -> "byte"
    | :? bigint -> "bigint"
    | :? E as e -> sprintf "E %d" (int e)
    | :? U -> "U"
    | :? (int list) as l -> sprintf "int list %d" (List.length l)
    | :? (string list) -> "string list"
    | :? (int[]) as a -> sprintf "int[] %d" a.Length
    | :? (int * string) as t -> sprintf "tuple %d" (fst t)
    | :? (int option) as o -> sprintf "int option %d" (Option.get o)
    | :? G<int> -> "G<int>"
    | :? G<string> -> "G<string>"
    | :? S -> "S"
    | :? D -> "D"
    | :? C -> "C"
    | :? exn as e -> "exn " + e.Message
    | :? (int -> int) as f -> sprintf "fun %d" (f 1)
    | :? unit -> "unit"
    | _ -> "other"
[<EntryPoint>]
let main _ =
    let all: obj list = [ box 1; box "a"; 1.5; 2.5f; true; 'c'; 7L; 7u; 7uy; 7I; E.B; R; G 1; [1; 2]; ["a"]; ([]: int list); ([]: string list); [| 1 |]; [| "a" |]; (1, "a"); (1, 2); Some 1; Some "a"; (None: int option); { V = 1 }; { V = "a" }; { Q = 1 }; C(); D(); X 1; Failure "f"; (fun x -> x + 1); (); null; (null: string); 7s; [[1]]; 0; false; "" ]
    all |> List.iter (fun x -> printfn "%s" (kind x))
    0
