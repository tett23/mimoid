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
  line "take few" (fun () -> read (Seq.take 3 (src 2)))
  line "take negative" (fun () -> let s = Seq.take -1 (src 2) in printf "made")
  line "init negative" (fun () -> let s = Seq.init -1 id in printf "made")
  line "skip few" (fun () -> let s = Seq.skip 3 (src 2) in printf "made "; read s)
  line "head empty" (fun () -> printf "%d" (Seq.head (src 0)))
  line "last empty" (fun () -> printf "%d" (Seq.last (src 0)))
  line "max empty" (fun () -> printf "%d" (Seq.max (src 0)))
  line "reduce empty" (fun () -> printf "%d" (Seq.reduce (+) (src 0)))
  line "item few" (fun () -> printf "%d" (Seq.item 5 (src 2)))
  line "item negative" (fun () -> printf "%d" (Seq.item -1 (src 2)))
  line "find none" (fun () -> printf "%d" (Seq.find (fun x -> x > 5) (src 2)))
  line "windowed 0" (fun () -> let s = Seq.windowed 0 (src 2) in printf "made")
  line "chunk 0" (fun () -> let s = Seq.chunkBySize 0 (src 2) in printf "made")
  line "replicate -1" (fun () -> let s = Seq.replicate -1 0 in printf "made")
  line "step 0" (fun () -> let s = seq { 1 .. List.length [] .. 3 } in printf "made")
  line "for matches" (fun () -> read (seq { for Some x in [Some 1; None] do yield x }))
  line "loop skips" (fun () -> for Some x in Seq.ofList [Some 1; None; Some 3] do printf "%d " x)
  0
