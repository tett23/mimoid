module Main

type Box = { A: int } with
  member this.Show() = sprintf "plain %d" this.A
let first = { A = 1 }
let shown = (first).Show()
type Box<'T> = { A: 'T } with
  member this.Show() = "generic"

type Shape =
  | Dot
  | Line of int
  member this.Show() = match this with Dot -> "dot" | Line n -> sprintf "line %d" n
let named x = match x with Dot -> "dot" | Line n -> string (n + 1)
let dot = Dot
module Inner =
  let other x = match x with Dot -> "inner dot" | Line n -> string (n + 2)
type Shape<'T> =
  | Dot
  | Line of 'T
  member this.Show() = match this with Dot -> "generic dot" | Line _ -> "generic line"

let plain (x: Box) = x.A + 1

[<EntryPoint>]
let main _ =
  let b = { A = "s" }
  let c: Box = { A = 5 }
  let d = { Box.A = 6 }
  let e = { c with A = 7 }
  let f: Box list = [{ A = 8 }]
  printfn "%s %s %s %s" shown ((first).Show()) (b.Show()) (c.Show())
  printfn "%s %s %s" (d.Show()) (e.Show()) ((List.head f).Show())
  printfn "%d %b %b" (plain { A = 3 }) (first = { A = 1 }) (c = first)
  printfn "%s %s %s" (named (Shape.Line 3)) (named dot) ((dot).Show())
  printfn "%s %s" (Inner.other (Shape.Line 3)) (Inner.other dot)
  printfn "%s" ((Line 4).Show())
  0
