module Main
type Inner = { V: int; W: int }
type Outer = { I: Inner; N: int }
type Deep = { O: Outer; mutable M: Inner; T: string }
type OnlyA = { A: int }
type G<'a> = { X: 'a; Y: Inner }
module Lib =
    type R = { A: int; B: int }
    type S = { R: R; K: int }
open Lib
let tick (n: int) = printf "%d " n; n
let mk () = printf "mk "; { A = 1; B = 2 }
let show o = printfn "%d %d %d" o.I.V o.I.W o.N
let change r = { r with I.W = 7 }
let changeB r = { r with B = 5 }
let change2 (r: G<'a>) = { r with Y.V = 9 }
[<EntryPoint>]
let main _ =
    let o = { I = { V = 1; W = 2 }; N = 3 }
    show { o with I.W = 30; N = 4 }
    show { o with I.W = tick 30; N = tick 4; I.V = tick 5 }
    show { o with Outer.I.W = 8 }
    show o
    show (change o)
    let d = { O = o; M = { V = 5; W = 6 }; T = "t" }
    let e = { d with O.I.W = tick 1; T = "u"; O.N = tick 2; M.V = tick 3; O.I.V = tick 4 }
    show e.O
    printfn "%d %d %s" e.M.V e.M.W e.T
    d.M <- { V = 50; W = 60 }
    printfn "%d %d" e.M.V { d with M.V = 1 }.M.W
    let g = change2 { X = "x"; Y = { V = 1; W = 2 } }
    printfn "%s %d %d" g.X g.Y.V g.Y.W
    let r = { mk () with B = tick 2; A = tick 1 }
    printfn "%d %d" r.A r.B
    let s = { { R = r; K = 1 } with Lib.R.A = 5 }
    printfn "%d %d %d" s.R.A s.R.B s.K
    let t = { r with A = 7 }
    printfn "%d %d %d %d %d" t.A t.B r.A r.B (changeB r).B
    printfn "%d" { { OnlyA.A = 1 } with A = 2 }.A
    let n = { o with I = { o.I with W = 20 } }
    show n
    let q = { r with R.A = 6 }
    printfn "%d %d" q.A q.B
    0
