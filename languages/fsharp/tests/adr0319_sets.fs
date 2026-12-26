module Main
type U = C of seq<int>
type R = { mutable S: seq<int> }
type K(s: seq<int>) =
    member _.S = s
    member _.M(t: seq<int>) = printfn "%A %A" s t
    static member St(t: seq<int>) = printfn "%A" t
let set = Set.ofList [2; 1]
let f () : seq<int> = set
let g b : seq<int> = if b then set else [3]
let h n : seq<int> =
    match n with
    | 0 -> set
    | _ -> [| 3 |]
let p (s: seq<int>) = printfn "%A" s
let p2 (s: seq<int>, t: seq<int>) = printfn "%A %A" s t
[<EntryPoint>]
let main _ =
    p set
    set |> p
    p <| set
    (p << id) set
    p (f ())
    p (g true)
    p (g false)
    p (h 0)
    p (h 1)
    p2 (set, set)
    printfn "%A" (C set)
    let r = { S = set }
    printfn "%A" r
    r.S <- Set.add 5 set
    printfn "%A" r
    K(set).M(set)
    K.St set
    let u: seq<int> = upcast set
    p u
    let l: seq<int> list = [ set; [1] ]
    printfn "%A" l
    let mutable m: seq<int> = [1]
    m <- set
    printfn "%A" m
    let a: seq<int>[] = [| [1] |]
    a.[0] <- set
    printfn "%A" a
    let q = seq { yield! set }
    printfn "%A" q
    let z: seq<int> = (let y = set in y)
    printfn "%A %b %b" z (z = m) (z = [1; 2])
    let t: seq<int> * int = (set, 1)
    printfn "%A" t
    let o: seq<int> option = Some set
    printfn "%A" o
    let k: seq<int> -> unit = fun s -> printfn "%A" s
    k set
    List.iter p [ set; set ]
    let w: int -> seq<int> = fun _ -> set
    printfn "%A" (w 1)
    let v: seq<int> option list = [ Some set; None; Some [1] ]
    printfn "%A" v
    let one: seq<int> list = List.singleton set
    printfn "%A" one
    let box1: obj option = Some 1
    printfn "%b" (match box1 with Some (:? int as i) -> i = 1 | _ -> false)
    let ok: Result<seq<int>, string> = Ok set
    printfn "%A" ok
    printfn "%d %d" (Seq.length set) (Seq.sum set)
    for x in f () do printf "%d " x
    printfn "%s" (String.concat "," (Set.ofList ["b"; "a"]))
    printfn "%A" (Set.unionMany [set; Set.ofList [9]])
    0
