module Main

let g () = max 1 2
let max _ _ = 9
printfn "%d %d" (g ()) (max 1 2)

module A =
    let v = 2
    let max _ _ = 5

let v = 1
let v0 = v
open A
printfn "%d %d %d" v0 v (max 1 2)

module B =
    let v = 1
    module M =
        let g () = v
    let w = 2
    module N =
        let v = 3
        let h () = v + w
    let after () = v
printfn "%d %d %d" (B.M.g ()) (B.N.h ()) (B.after ())

let f x = x + 1
module C =
    let g x = f x
    let f x = f x * 10
    let h x = f x
printfn "%d %d %d" (C.g 1) (C.f 1) (C.h 1)

let a = List.map (fun x -> x + 1) [ 1; 2 ]
module List =
    let map _ _ = "own"
    let size xs = List.length xs
let b = List.map 1 2
printfn "%A %s %d %d" a b (List.size [ 1; 2; 3 ]) (List.length [ 1 ])

let isEven n = "outer"
let rec even n = if n = 0 then true else odd (n - 1)
and odd n = if n = 0 then false else even (n - 1)
printfn "%b %b" (even 10) (odd 10)

module rec R =
    let first () = second Later.third
    let second (n: int) = n + 20
    module Later =
        let third = 3
printfn "%d" (R.first ())

module Auto =
    [<AutoOpen>]
    module Hidden =
        let secret = "secret"
        [<AutoOpen>]
        module Deeper =
            let depth = 2
    let use1 = secret, depth
let secret = "mine"
printfn "%A %s" Auto.use1 secret
open Auto
printfn "%s %d" secret depth

[<AutoOpen>]
module Late =
    let secret = "late"
printfn "%s" secret

type Case = Top | Bottom
let caseOf x = match x with Top -> "top" | Bottom -> "bottom"
module Shadow =
    let Top = 5
    let name x = match x with Top -> "top" | Bottom -> "bottom"
    let number = Top
printfn "%s %s %d" (caseOf Top) (Shadow.name Bottom) Shadow.number
module Pattern =
    let (|Top|Under|) x = if x > 3 then Top else Under
    let side x = match x with Top -> "active top" | Under -> "under"
    let whole = Top
printfn "%s %s %s" (Pattern.side 5) (Pattern.side 1) (caseOf Pattern.whole)
[<Literal>]
let Limit = 3
let limited x = match x with Limit -> "limit" | _ -> "free"
module Limits =
    [<Literal>]
    let Limit = 4
    let limited x = match x with Limit -> "limit" | _ -> "free"
printfn "%s %s %s" (limited 3) (Limits.limited 3) (Limits.limited 4)

let (+.) a b = a + b
let sum = 1 +. 2
module Operators2 =
    let (+.) a b = a * b
    let product = 3 +. 4
printfn "%d %d %d" sum Operators2.product (3 +. 4)

printfn "%d" (Lib.max 1 2)
open Lib
printfn "%d %d" (max 1 2) v
let parity n = match n with Even -> "even" | Odd -> "odd"
let big n = match n with Big over -> over | _ -> 0
let atLimit n = match n with Limit -> true | _ -> false
let shape s = match s with Dot -> 0 | Line n -> n
printfn "%s %s %d %d" (parity 4) (parity 5) (big 12) (big 3)
printfn "%b %b %d" (atLimit 6) (atLimit 3) (shape (Line 8))
printfn "%d" (Text.length "abc")
module Last =
    let max a b = a - b
    printfn "%d" (max 5 3)
printfn "%d" (max 5 3)
