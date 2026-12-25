module Base

type A(name: string) =
  let mutable count = 0
  member _.Name = name
  member _.Count = count
  member _.Add n = count <- count + n
  member this.Twice() = this.Add 1; this.Add 1; count

type D(n: string) =
  do printfn "open %s" n
  member _.Label = "D " + n
  interface System.IDisposable with
    member this.Dispose() = printfn "dispose %s of %s" n this.Label

let kind (a: A) =
  match a with
  | :? A as x -> "A " + x.Name
let test (x: A) = x :? A
