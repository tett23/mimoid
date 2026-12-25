module Main

type Pair<'T, 'U> = { First: 'T; Second: 'U } with
  member this.Show() = "two"
type Pair<'T> = { Both: 'T } with
  member this.Show() = "one"
type Pair = Pair<int, string>

type Result = { Code: int } with
  member this.Show() = "own"

module B =
  type Box = { X: int } with
    member this.Show() = "B plain"
  type Box<'T> = { Y: 'T } with
    member this.Show() = "B generic"
    member this.Get() = this.Y

let zero (p: Pair) = p.Show() + p.Second
let one (p: Pair<string>) = p.Show() + p.Both
let two (p: Pair<string, _>) = p.Show() + p.First
let own (r: Result) = r.Code
let standard (r: Result<int, string>) = match r with Ok n -> n | Error s -> s.Length
let plain (x: B.Box) = x.Show()
let outside (x: B.Box<int>) = x.Get() + 1
let postfix (x: int B.Box) = x.Show()
let pairs (xs: Pair<string> list) = xs |> List.map (fun p -> p.Show()) |> String.concat " "

[<EntryPoint>]
let main _ =
  printfn "%s" (zero { First = 1; Second = "s" })
  printfn "%s %s" (one { Both = "b" }) (two { First = "f"; Second = 2 })
  printfn "%d %d %d" (own { Code = 7 }) (standard (Ok 8)) (standard (Error "abc"))
  printfn "%s %d %s" (plain { B.X = 1 }) (outside { B.Y = 4 }) (postfix { B.Y = 4 })
  printfn "%s" (pairs [{ Both = "a" }; { Both = "b" }])
  printfn "%s" (({ Code = 1 }: Result).Show())
  0
