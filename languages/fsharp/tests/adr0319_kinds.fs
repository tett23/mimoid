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
  line "array" (fun () ->
    let a = [| 1; 2; 3 |]
    let s = Seq.map id a
    a.[1] <- 9
    read s
    for x in a do
      if x = 1 then a.[2] <- 7
      printf "%d " x)
  line "ofSeq" (fun () -> printf "%A %A" (List.ofSeq (src 2)) (Array.ofSeq (src 2)))
  line "sets" (fun () -> printf "%A %A" (Set.toList (Set.ofSeq (src 2))) (Map.toList (Map.ofSeq (Seq.map (fun x -> (x, x)) (src 2)))))
  line "strings" (fun () -> printf "%s %s" (String.concat "," (Seq.map string (src 2))) "-")
  line "lists" (fun () -> printf "%A %A" (List.concat (seq { yield [1]; yield [2] })) (Array.concat (seq { yield [| 1 |]; yield [| 2 |] })))
  line "unionMany" (fun () -> printf "%A" (Set.toList (Set.unionMany (seq { yield Set.ofList [1]; yield Set.ofList [2] }))))
  line "kinds" (fun () -> printf "%d %d %d %d" (Seq.length [1; 2]) (Seq.length [| 1 |]) (Seq.length "abc") (Seq.length (Set.ofList [1; 2])))
  line "copies" (fun () ->
    let a = [| 1; 2 |]
    let b = Array.ofSeq a
    b.[0] <- 5
    printf "%d %d" a.[0] b.[0])
  line "elements" (fun () ->
    let a = [| 1; 2; 3 |]
    let whole = Seq.ofArray a
    let last = Array.toSeq a
    a.[2] <- 9
    printf "%d %d" (Seq.sum whole) (Seq.last last))
  line "characters" (fun () -> for c in Seq.rev (String.map id "abc") do printf "%c" c)
  0
