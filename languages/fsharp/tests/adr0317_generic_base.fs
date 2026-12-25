module Main

type Command() =
  member _.Name = "plain"
  member val Count = 1 with get, set
type Command<'T>(value: 'T) =
  inherit Command()
  member _.Value = value

type Other() =
  inherit Command()
  member _.More = "other"

let describe (c: Command) =
  match c with
  | :? Other as o -> "other " + o.More
  | _ -> c.Name

[<EntryPoint>]
let main _ =
  let c = Command<int>(5)
  printfn "%s %d" c.Name c.Value
  let plain = Command()
  printfn "%s %s" (describe (c :> Command)) (describe plain)
  let o = Other()
  printfn "%s" (describe o)
  o.Count <- o.Count + 4
  c.Count <- 9
  printfn "%d %d %d" o.Count c.Count plain.Count
  let up = o :> Command
  up.Count <- 20
  printfn "%d %d" o.Count up.Count
  try
    let down = plain :?> Other
    printfn "%s" down.More
  with :? System.InvalidCastException as e -> printfn "%s" e.Message
  0
