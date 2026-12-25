module Main

let line name f =
  printf "%s: " name
  (try f () with e -> printf "!%s" e.Message)
  printfn ""
let three () = Seq.init 3 (fun i -> printf "f%d " i; i)
let count s = printf "%d" (Seq.length s)

[<EntryPoint>]
let main _ =
  line "append" (fun () -> count (Seq.append (three ()) (three ())))
  line "yield!" (fun () -> count (seq { yield 1
                                        yield! three () }))
  line "only yield!" (fun () -> count (seq { yield! three () }))
  line "yield! in try" (fun () -> count (seq { try yield! three () finally printf "fin " }))
  line "for" (fun () -> count (seq { for x in [1; 2] do yield! three () }))
  line "for over" (fun () -> count (seq { for x in three () do yield 1 }))
  line "concat" (fun () -> count (Seq.concat [three (); three ()]))
  line "collect" (fun () -> count (Seq.collect (fun _ -> three ()) [1]))
  line "skip" (fun () -> count (Seq.skip 1 (three ())))
  line "take" (fun () -> count (Seq.take 2 (three ())))
  line "truncate" (fun () -> count (Seq.truncate 2 (three ())))
  line "map" (fun () -> count (Seq.map id (three ())))
  line "cache" (fun () -> let c = Seq.cache (three ()) in count c; count c)
  line "delay" (fun () -> count (Seq.delay three))
  line "readonly" (fun () -> count (Seq.readonly (three ())))
  line "cast" (fun () -> count (Seq.cast<int> (three ())))
  line "tryItem" (fun () -> printf "%A %A" (Seq.tryItem 1 (three ())) (Seq.tryItem 7 (three ())))
  line "item" (fun () -> printf "%d" (Seq.item 1 (three ())))
  line "last" (fun () -> printf "%d" (Seq.last (three ())))
  line "isEmpty" (fun () -> printf "%b" (Seq.isEmpty (three ())))
  line "skip 5" (fun () -> count (Seq.skip 5 (three ())))
  line "take 9" (fun () -> count (Seq.take 9 (three ())))
  line "init fails" (fun () ->
    let s = Seq.init 3 (fun i -> if i = 1 then failwith "one" else i)
    count s
    for x in seq { try yield! s finally printf " fin" } do printf " %d" x)
  line "init in with" (fun () ->
    let s = Seq.init 3 (fun i -> if i = 1 then failwith "one" else i)
    for x in seq { try yield! s with _ -> yield 9 } do printf " %d" x)
  line "init in for" (fun () ->
    let s = Seq.init 3 (fun i -> if i = 1 then failwith "one" else i)
    let t = seq {
      try
        for y in s do yield y
      with _ -> yield 9 }
    for x in t do printf " %d" x)
  line "groupBy" (fun () ->
    for (k, items) in Seq.groupBy (fun (s: string) -> s.Length) ["a"; "bb"; "c"; "dd"] do
      printf "%d=%s " k (String.concat "," items))
  line "groupBy keys" (fun () ->
    for (k, items) in Seq.groupBy (fun x -> if x > 2 then "big" else "small") [3; 1; 4; 2] do
      printf "%s=%d " k (Seq.sum items))
  line "distinct" (fun () -> printf "%s" (String.concat "," (Seq.distinct ["a"; "b"; "a"])))
  line "sort" (fun () -> printf "%s" (String.concat "," (Seq.sort ["b"; "a"; "c"])))
  line "sums" (fun () -> printf "%.1f %.1f" (Seq.sum (seq { yield 1.5; yield 2.0 })) (Seq.sumBy float (seq { 1 .. 3 })))
  line "max" (fun () -> printf "%s %.1f" (Seq.max (seq { yield "a"; yield "c"; yield "b" })) (Seq.min (seq { yield 1.5; yield 0.5 })))
  line "contains" (fun () -> printf "%b %b" (Seq.contains "c" (seq { yield "a"; yield "c" })) (Seq.contains 1.5 (seq { yield 2.0 })))
  line "two readers" (fun () ->
    let c = Seq.cache (seq { for i in 1 .. 3 do
                               printf "<%d>" i
                               yield i })
    for a in c do
      for b in Seq.truncate a c do printf "%d%d " a b)
  line "chars" (fun () -> for c in seq { 'a' .. 'c' } do printf "%c" c)
  line "unsigned" (fun () -> for c in seq { 250uy .. 2uy .. 255uy } do printf "%d " c)
  line "down" (fun () -> for c in seq { 3 .. -1 .. 1 } do printf "%d " c)
  line "none" (fun () -> count (seq { 3 .. 1 }))
  line "for to" (fun () -> for x in seq { for i = 1 to 2 do yield i * 3 } do printf "%d " x)
  line "array comprehension" (fun () -> printf "%A %A" [| for x in seq { 1 .. 2 } do yield x; yield! three () |] [ for c in "ab" -> c ])
  line "comprehension fails" (fun () ->
    printf "%A" [ for x in seq { try yield 1 finally printf "fin " } do
                    failwith "body"
                    yield x ])
  line "tuple" (fun () -> for (a, b) in Map.toSeq (Map.ofSeq (seq { yield ("x", 1); yield ("a", 2) })) do printf "%s%d " a b)
  0
