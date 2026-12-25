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
  let rec down n = seq {
    yield n
    if n > 1 then yield! down (n - 1) }
  line "tail" (fun () -> printf "%d" (Seq.length (down 1000000)))
  line "skip many" (fun () -> printf "%d" (Seq.length (Seq.filter (fun x -> x < 0) (seq { 1 .. 1000000 }))))
  line "collect empty" (fun () -> printf "%d" (Seq.length (Seq.collect (fun _ -> []) (seq { 1 .. 1000000 }))))
  0
