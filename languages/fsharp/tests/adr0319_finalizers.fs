module Main

type D(name: string) =
  do printf "+%s " name
  interface System.IDisposable with
    member _.Dispose() = printf "~%s " name

type Bad(name: string) =
  interface System.IDisposable with
    member _.Dispose() =
      printf "~%s " name
      failwith ("dispose " + name)

let u2 () = seq {
  use a = new D("a")
  use b = new D("b")
  yield 1
  yield 2 }
let tf () = seq {
  try
    yield 1
    yield 2
  finally printf "fin " }
let outer () = seq {
  use o = new D("o")
  yield! u2 ()
  yield 3 }
let src n = seq { for i in 1 .. n do
                    printf "<%d>" i
                    yield i }
let read (s: seq<int>) = for x in s do printf "%d " x
let line name f =
  printf "%s: " name
  (try f () with e -> printf "!%s" e.Message)
  printfn ""
let inside () =
  use d = new D("d")
  seq { yield 1 }

[<EntryPoint>]
let main _ =
  line "all" (fun () -> read (u2 ()))
  line "take 1" (fun () -> read (Seq.take 1 (u2 ())))
  line "body" (fun () -> for x in u2 () do failwith "body")
  line "iter" (fun () -> Seq.iter (fun x -> failwith "body") (u2 ()))
  line "fold" (fun () -> Seq.fold (fun a x -> if x = 2 then failwith "body" else a) 0 (u2 ()) |> ignore)
  line "exists" (fun () -> printf "%b" (Seq.exists (fun x -> x = 1) (tf ())))
  line "head" (fun () -> printf "%d" (Seq.head (tf ())))
  line "raise in try" (fun () -> read (seq {
    try
      yield 1
      failwith "boom"
    finally printf "fin " }))
  line "nested" (fun () -> read (outer ()))
  line "nested take" (fun () -> read (Seq.take 1 (outer ())))
  line "pipeline" (fun () -> outer () |> Seq.map (fun x -> x * 2) |> Seq.filter (fun x -> x > 0) |> Seq.take 1 |> read)
  line "map raises" (fun () -> read (Seq.map (fun x -> if x = 2 then failwith "map" else x) (u2 ())))
  line "filter raises" (fun () -> read (Seq.filter (fun x -> if x = 2 then failwith "filter" else true) (u2 ())))
  line "with" (fun () -> read (seq {
    try
      yield 1
      failwith "boom"
    with _ -> yield 9 }))
  line "with none" (fun () -> read (seq {
    try
      yield 1
      failwith "boom"
    with :? System.ArgumentException -> yield 9 }))
  line "inside" (fun () -> let s = inside () in read s)
  line "for of use" (fun () -> read (seq { for x in u2 () do
                                             use c = new D("c" + string x)
                                             yield x }))
  line "for take" (fun () -> read (Seq.take 1 (seq { for x in u2 () do yield! tf () })))
  line "body raises" (fun () -> read (seq { for x in u2 () do
                                              if x = 2 then failwith "two"
                                              yield x }))
  line "collect" (fun () -> read (Seq.take 1 (Seq.collect (fun _ -> tf ()) (u2 ()))))
  line "zip" (fun () -> for (a, b) in Seq.take 1 (Seq.zip (u2 ()) (tf ())) do printf "%d " (a + b))
  line "append" (fun () -> read (Seq.take 3 (Seq.append (tf ()) (u2 ()))))
  line "bad" (fun () -> read (seq {
    use a = new D("a")
    use b = new Bad("b")
    yield 1 }))
  line "bad take" (fun () -> read (Seq.take 1 (seq {
    use a = new D("a")
    use b = new Bad("b")
    yield 1
    yield 2 })))
  line "bad body" (fun () -> for x in seq { use b = new Bad("b") in yield 1 } do failwith "body")
  0
