module Main

type Box = { A: int } with
  member this.Show() = sprintf "plain %d" this.A
  member this.Size = 1
  static member Name = "Box"
  static member Make n = { A = n }

type Box<'T> = { B: 'T } with
  member this.Show() = "generic"
  member this.Size = 2
  static member Name = "Box<T>"
  static member Make(x: 'T) = { B = x }

type Cell() =
  member _.Get() = 1
  member val Value = 10 with get, set

type Cell<'T>(x: 'T) =
  member _.Get() = 2
  member _.Item = x
  member val Value = 20 with get, set

type Shape =
  | Dot
  | Line of int
  member this.Show() = match this with Dot -> "dot" | Line n -> sprintf "line %d" n

type Shape<'T> =
  | Dot
  | Line of 'T * string
  member this.Show() = match this with Dot -> "generic dot" | Line (_, s) -> "generic line " + s

type Op =
  abstract Run: int -> int
type Op<'T> =
  abstract Run: 'T -> string
  abstract Name: string -> string

type Box with
  member this.More = this.A + 1
type Box<'T> with
  member this.More = "more"

[<EntryPoint>]
let main _ =
  let a = { A = 1 }
  let b = { B = "x" }
  printfn "%s %s" (a.Show()) (b.Show())
  printfn "%d %d" a.Size b.Size
  printfn "%s %s %s" Box.Name Box<int>.Name Box<string>.Name
  printfn "%d %s" (Box.Make 3).A (Box<string>.Make "y").B
  printfn "%d %s" a.More b.More
  let c = Cell()
  let d = Cell<string>("z")
  let e = new Cell<int>(5)
  printfn "%d %d %d %s %d" (c.Get()) (d.Get()) (e.Get()) d.Item e.Item
  c.Value <- c.Value + 1
  d.Value <- d.Value + 1
  printfn "%d %d" c.Value d.Value
  let s = Shape.Line 4
  let t = Shape<int>.Line (4, "four")
  printfn "%s %s %s" (s.Show()) (t.Show()) ((Shape<int>.Dot).Show())
  printfn "%A %A %A %A" a b s t
  let o = { new Op with member _.Run x = x + 1 }
  let p = { new Op<int> with
              member _.Run x = "run " + string x
              member _.Name s = "name " + s }
  printfn "%d %s %s" (o.Run 1) (p.Run 1) (p.Name "n")
  printfn "%b %b" ({ A = 1 } = a) ({ B = "x" } = b)
  let boxes = List.map (fun n -> Box.Make n) [1; 2]
  printfn "%A" (boxes |> List.map (fun x -> x.A))
  0
