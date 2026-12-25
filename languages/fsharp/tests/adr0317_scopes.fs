module Main
open System
open Base

type B(name: string, extra: int) =
  inherit A(name + "!")
  let doubled = extra * 2
  member _.Extra = extra + doubled
  member this.Both = this.Name + string this.Extra

type C(x: int) =
  inherit B("c", x)
  member this.All = this.Both + string this.Count

type E(n: string) =
  inherit D(n + "e")
  do printfn "make %s" n
  member _.X = n

type Failing(n: string) =
  interface IDisposable with
    member _.Dispose() = printfn "fail %s" n; failwith ("dispose " + n)

let name (a: A) =
  match a with
  | :? C as c -> "C " + c.All
  | :? B as b -> sprintf "B %d %s" b.Extra b.Both
  | _ -> "A " + a.Name

let order () =
  use a = new D("a")
  use b = new D("b")
  printfn "body"
  42

let thrown () =
  use a = new D("t")
  failwith "body" |> ignore

let both () =
  use f = new Failing("f")
  failwith "body" |> ignore

let pass n =
  use _ = new D(string n)
  if n = 0 then "zero" else sprintf "n %d" n

let make n = { new IDisposable with member _.Dispose() = printfn "object %d" n }

[<EntryPoint>]
let main _ =
  let b = B("b", 3)
  let c = C 5
  printfn "%s | %s | %s" (name (A "a")) (name b) (name c)
  c.Add 4
  printfn "%d %d %s" (c.Twice()) c.Count c.All
  printfn "%s %b %b" (kind c) (test b) ((c :> A) :? B)
  printfn "%s" ((c :> A) :?> B).Both
  (try printfn "%s" ((A "z") :?> B).Both with :? InvalidCastException as e -> printfn "%s" e.Message)
  printfn "%d" (order ())
  (try thrown () with e -> printfn "%s" e.Message)
  (try both () with e -> printfn "%s" e.Message)
  printfn "%s" (pass 0)
  (use e = new E("x")
   printfn "%s %s" e.X e.Label)
  for i in 1 .. 2 do
    use d = make i
    printfn "loop %d" i
  let items = [ use d = new D("list")
                yield 1
                printfn "between"
                yield 2 ]
  printfn "%A" items
  using (new D("u")) (fun d -> printfn "%s" d.Label)
  let n: IDisposable = null
  (use x = n
   printfn "null")
  (make 9).Dispose()
  ((new D("cast")) :> IDisposable).Dispose()
  0
