module Main

type R = { mutable X: int; mutable Items: int[] }

[<Struct>]
type P = { mutable Y: int }

let attempt name f =
  try
    f ()
    printfn "%s: written" name
  with e -> printfn "%s: %s" name (Errors.message e)

let index i =
  printfn "index"
  i

let value v =
  printfn "value"
  v

let set (a: 'T[]) i v = a.[i] <- v

[<EntryPoint>]
let main _ =
  let a = [| 1; 2 |]
  attempt "last" (fun () -> a.[1] <- 3)
  attempt "after" (fun () -> a.[index 2] <- value 9)
  attempt "before" (fun () -> a.[index -1] <- value 9)
  attempt "empty" (fun () -> [||].[0] <- 9)
  attempt "generic" (fun () -> set a 5 9)
  attempt "Array.set" (fun () -> Array.set a 5 9)
  printfn "%A" a
  let r = { X = 1; Items = [| 4 |] }
  attempt "field" (fun () -> r.Items.[1] <- 9)
  printfn "%A" r.Items
  let rs = [| r |]
  attempt "field of an item" (fun () -> rs.[index 1].X <- value 9)
  attempt "item of a field of an item" (fun () -> rs.[0].Items.[index 1] <- value 9)
  printfn "%d" r.X
  let ps = [| { Y = 1 } |]
  attempt "field of a structure" (fun () -> ps.[index 1].Y <- value 9)
  attempt "field of a structure before" (fun () -> ps.[index -1].Y <- value 9)
  attempt "first structure" (fun () -> ps.[0].Y <- 7)
  printfn "%d" ps.[0].Y
  let nested = [| [| 1 |] |]
  attempt "nested" (fun () -> nested.[index 0].[index 1] <- value 9)
  attempt "nested outer" (fun () -> nested.[index 1].[index 0] <- value 9)
  printfn "%A" nested
  0
