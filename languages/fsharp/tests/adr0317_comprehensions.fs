module Main

[<EntryPoint>]
let main _ =
  printfn "%A" [| for i in 1 .. 2 do for j in 1 .. 2 -> i * 10 + j |]
  printfn "%A" [for i in 1 .. 3 do if i <> 2 then yield i]
  printfn "%A" [for i in 1 .. 2 do yield! [i; i * 10]]
  printfn "%A %A" [for i in 1 .. 3 do i * i] [1; if true then 2; 3]
  let mutable n = 0
  printfn "%A" [while n < 3 do
                  n <- n + 1
                  yield n]
  let present (items: int option list) =
    [for x in items do
      match x with
      | Some y -> yield y
      | None -> ()]
  printfn "%A" (present [Some 1; None; Some 3])
  let matching () = [for Some x in [Some 1; None; Some 3] -> x]
  printfn "%s" (try string (List.length (matching ())) with e -> e.Message)
  printfn "%A" [try yield 1
                    printf "body "
                    yield 2
                finally printf "end "]
  let order = [for i in 1 .. 2 do
                 printf "a%d " i
                 yield i
                 printf "b%d " i
                 yield i * 2]
  printfn "%A" order
  printfn "%d" (Seq.length (seq { for i in 1 .. 4 do if i % 2 = 0 then yield i }))
  0
