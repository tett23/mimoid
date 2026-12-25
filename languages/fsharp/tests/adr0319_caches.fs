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
  line "twice" (fun () -> let s = src 2 in printf " %d" (Seq.sum s + Seq.sum s))
  line "delay" (fun () -> let s = Seq.delay (fun () -> printf "d"; src 1) in printf "made "; read s; read s)
  line "cache" (fun () ->
    let c = Seq.cache (src 3)
    printf "%d " (Seq.head c)
    printf "%d " (Seq.sum c)
    printf "%d" (Seq.sum c))
  line "cache raises" (fun () ->
    let n = ref 0
    let c = Seq.cache (seq { yield 1
                             n.Value <- n.Value + 1
                             failwith ("x" + string n.Value) })
    for _ in 1 .. 2 do
      try read c with e -> printf "!%s " e.Message)
  line "cache use" (fun () ->
    let c = Seq.cache (u2 ())
    printf "%d " (Seq.head c)
    read c
    read c)
  0
