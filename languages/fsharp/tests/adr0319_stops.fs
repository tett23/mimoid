module Main

type D(name: string) =
  interface System.IDisposable with
    member _.Dispose() = printf "~%s " name
let src name n = seq {
  use d = new D(name)
  for i in 1 .. n do
    printf "%s%d " name i
    yield i
  printf "%s end " name }
let bad name = seq {
  use d = new D(name)
  yield 1
  failwith name }
let line name f =
  printf "%s: " name
  (try f () with e -> printf "!%s" e.Message)
  printfn ""
let read s = for x in s do printf "[%d] " x
let add a b = a + b

[<EntryPoint>]
let main _ =
  line "map2 short long" (fun () -> read (Seq.map2 add (src "a" 1) (src "b" 3)))
  line "map2 long short" (fun () -> read (Seq.map2 add (src "a" 3) (src "b" 1)))
  line "map2 same" (fun () -> read (Seq.map2 add (src "a" 1) (src "b" 1)))
  line "zip short long" (fun () -> read (Seq.map fst (Seq.zip (src "a" 1) (src "b" 3))))
  line "zip long short" (fun () -> read (Seq.map fst (Seq.zip (src "a" 3) (src "b" 1))))
  line "zip same" (fun () -> read (Seq.map fst (Seq.zip (src "a" 1) (src "b" 1))))
  line "map2 stopped" (fun () -> read (Seq.take 1 (Seq.map2 add (src "a" 3) (src "b" 3))))
  line "zip stopped" (fun () -> read (Seq.take 1 (Seq.map fst (Seq.zip (src "a" 3) (src "b" 3)))))
  line "map2 first fails" (fun () -> read (Seq.map2 add (bad "a") (src "b" 3)))
  line "zip first fails" (fun () -> read (Seq.map fst (Seq.zip (bad "a") (src "b" 3))))
  line "map2 function fails" (fun () -> read (Seq.map2 (fun a b -> if a = 2 then failwith "f" else a) (src "a" 3) (src "b" 3)))
  line "zip delayed" (fun () ->
    let init n = Seq.init n (fun i -> printf "f%d " i; i)
    printf "%d" (Seq.length (Seq.zip (init 1) (init 2))))
  line "map2 delayed" (fun () ->
    let init n = Seq.init n (fun i -> printf "f%d " i; i)
    printf "%d" (Seq.length (Seq.map2 add (init 1) (init 2))))
  line "truncate stops" (fun () -> read (Seq.truncate 1 (src "a" 3)))
  line "takeWhile stops" (fun () -> read (Seq.takeWhile (fun x -> x < 2) (src "a" 3)))
  line "pairwise stops" (fun () -> printf "%d " (fst (Seq.head (Seq.pairwise (src "a" 3)))))
  line "windowed stops" (fun () -> printf "%d " (Seq.length (Seq.head (Seq.windowed 2 (src "a" 3)))))
  line "chunks stop" (fun () -> printf "%d " (Seq.length (Seq.head (Seq.chunkBySize 2 (src "a" 3)))))
  line "scan stops" (fun () -> printf "%d " (Seq.item 1 (Seq.scan add 0 (src "a" 3))))
  line "scan at first" (fun () -> printf "%d " (Seq.head (Seq.scan add 0 (src "a" 3))))
  line "skip stops" (fun () -> printf "%d " (Seq.head (Seq.skip 1 (src "a" 3))))
  line "skipWhile stops" (fun () -> printf "%d " (Seq.head (Seq.skipWhile (fun x -> x < 2) (src "a" 3))))
  line "while stops" (fun () -> read (Seq.take 1 (seq { while true do yield! src "a" 2 })))
  line "with stops" (fun () -> read (Seq.take 1 (seq { try yield! src "a" 2 with _ -> yield 9 })))
  line "handler" (fun () -> read (seq { try yield! bad "a" with e -> yield! src "h" 1 }))
  line "distinct stops" (fun () -> read (Seq.take 2 (Seq.distinct (src "a" 3))))
  line "sort reads" (fun () -> read (Seq.take 1 (Seq.sort (src "a" 2))))
  line "groups read" (fun () -> printf "%d " (fst (Seq.head (Seq.groupBy (fun x -> x % 2) (src "a" 3)))))
  line "comprehension" (fun () -> read [for x in src "a" 2 do
                                          for y in src "b" 1 do yield x + y])
  line "loop in loop" (fun () ->
    for x in src "a" 2 do
      for y in src "b" 1 do printf "[%d] " (x + y))
  line "async" (fun () -> Async.RunSynchronously (async {
    for x in src "a" 2 do printf "[%d] " x }))
  0
