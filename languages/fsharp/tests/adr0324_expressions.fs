module Main

type Only<'T> = { V: 'T } with
  static member Make(x: 'T) = { V = x }
  static member Name = "only"
type Counter<'T>(x: 'T) =
  member _.Get() = x
type Both =
  | A
  static member Name = "plain"
type Both<'T> =
  | A
  static member Name = "generic"

[<EntryPoint>]
let main _ =
  printfn "%d %s" (Only.Make 3).V (Only.Make "s").V
  printfn "%s %s" Only<int>.Name Both.Name
  printfn "%d %s" ((Counter 3).Get()) ((new Counter<string>("c")).Get())
  printfn "%d" ((Counter(4)).Get())
  0
