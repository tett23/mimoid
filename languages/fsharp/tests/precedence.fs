module Main

let next x = x + 1
let twice x = x * 2

[<EntryPoint>]
let main _ =
  printfn "%b" ([ 1; 2 ] |> List.head = 1)
  printfn "%b" ([ 1; 2 ] |> List.map next |> List.head > 1)
  printfn "%b" (1 = 2 |> not)
  printfn "%b" (1 < 2 = true)
  printfn "%b" (next >> twice <| 3 = 8)
  printfn "%b" (next << twice <| 3 = 7)
  printfn "%b" (1 |> next = 2 && 3 |> twice = 7)
  printfn "%b" (1 |> next = 3 || 3 |> twice = 6)
  printfn "%b" (false && true || true)
  printfn "%b" (true || true && false)
  printfn "%b" ([ 1 ] @ [ 2; 3 ] |> List.length = 3)
  printfn "%d" (1 :: [ 2 ] @ 3 :: [ 4 ] |> List.length)
  printfn "%d" (10 - 3 - 2 |> next)
  printfn "%d" (24 / 4 / 2 * 3 % 5)
  let mutable r = 0
  r <- 1 + 2 |> twice
  printfn "%d" r
  0
