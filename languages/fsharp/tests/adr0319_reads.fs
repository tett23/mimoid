module Main

let src n = seq { for i in 1 .. n do
                    printf "<%d>" i
                    yield i }
let read (s: seq<int>) = for x in s do printf "[%d]" x
let line name f =
  printf "%s: " name
  f ()
  printfn ""
let tick s x = printf "%s" s; x

[<EntryPoint>]
let main _ =
  line "made" (fun () -> let s = src 2 in printf "made")
  line "head" (fun () -> printf " %d" (Seq.head (src 3)))
  line "twice" (fun () -> let s = src 2 in printf " %d" (Seq.sum s + Seq.sum s))
  line "take sum" (fun () -> printf " %d" (Seq.sum (Seq.take 2 (src 3))))
  line "map filter" (fun () ->
    let doubled = src 3 |> Seq.map (fun x -> printf "m%d " x; x * 2)
    read (Seq.filter (fun x -> printf "f%d " x; x > 2) doubled))
  line "take" (fun () -> read (Seq.take 2 (src 5)))
  line "take 0" (fun () -> read (Seq.take 0 (src 5)))
  line "truncate" (fun () -> read (Seq.truncate 2 (src 5)); read (Seq.truncate 5 (src 2)); read (Seq.truncate -1 (src 2)))
  line "takeWhile" (fun () -> read (Seq.takeWhile (fun i -> i < 2) (src 4)))
  line "skipWhile" (fun () -> read (Seq.skipWhile (fun i -> i < 3) (src 4)))
  line "skip" (fun () -> read (Seq.skip 2 (src 4)); read (Seq.skip -1 (src 1)))
  line "collect" (fun () -> read (Seq.collect src (src 2)))
  line "collect list" (fun () -> read (Seq.collect (fun x -> [x; x * 10]) (src 2)))
  line "concat" (fun () -> read (Seq.concat [src 2; src 1]))
  line "zip" (fun () -> for (a, b) in Seq.zip (src 2) (src 3) do printf "[%d %d]" a b)
  line "zip b" (fun () -> for (a, b) in Seq.zip (src 3) (src 2) do printf "[%d %d]" a b)
  line "map2" (fun () -> read (Seq.map2 (fun a b -> a * b) (src 3) (src 2)))
  line "mapi" (fun () -> read (Seq.mapi (fun i x -> i * x) (src 3)))
  line "choose" (fun () -> read (Seq.choose (fun x -> if x = 2 then None else Some (x * 5)) (src 3)))
  line "indexed" (fun () -> for (i, x) in Seq.indexed (src 2) do printf "[%d %d]" i x)
  line "scan" (fun () -> read (Seq.scan (fun a x -> printf "s%d" x; a + x) 0 (src 3)))
  line "append" (fun () -> read (Seq.append (src 1) (src 2)))
  line "pairwise" (fun () -> for (a, b) in Seq.pairwise (src 3) do printf "[%d %d]" a b)
  line "windowed" (fun () -> for w in Seq.windowed 2 (src 3) do printf "[%d %d]" w.[0] w.[1])
  line "chunks" (fun () -> for w in Seq.chunkBySize 2 (src 3) do printf "[%d]" w.Length)
  line "distinct" (fun () -> read (Seq.distinct (Seq.append (src 2) (src 3))))
  line "distinctBy" (fun () -> read (Seq.distinctBy (fun x -> x % 2) (src 4)))
  line "sortBy" (fun () -> let s = Seq.sortBy (fun x -> -x) (src 3) in printf "made "; read s)
  line "sort" (fun () -> let s = Seq.sort (src 2) in printf "made "; read s)
  line "sortWith" (fun () -> let s = Seq.sortWith (fun a b -> compare b a) (src 2) in printf "made "; read s)
  line "rev" (fun () -> let s = Seq.rev (src 3) in printf "made "; read s)
  line "groupBy" (fun () ->
    let s = Seq.groupBy (fun x -> x % 2) (src 3)
    printf "made "
    for (k, items) in s do
      printf "%d=" k
      read items)
  line "isEmpty" (fun () -> printf " %b %b" (Seq.isEmpty (src 3)) (Seq.isEmpty (src 0)))
  line "item" (fun () -> printf " %d" (Seq.item 1 (src 3)))
  line "tryItem" (fun () -> printf " %d" (Option.defaultValue 0 (Seq.tryItem 1 (src 3))))
  line "exists" (fun () -> printf " %b" (Seq.exists (fun x -> x = 2) (src 3)))
  line "forall" (fun () -> printf " %b" (Seq.forall (fun x -> x < 2) (src 3)))
  line "contains" (fun () -> printf " %b" (Seq.contains 2 (src 3)))
  line "find" (fun () -> printf " %d" (Seq.find (fun x -> x = 2) (src 3)))
  line "tryFind" (fun () -> printf " %d" (Option.defaultValue 0 (Seq.tryFind (fun x -> x = 2) (src 3))))
  line "pick" (fun () -> printf " %d" (Seq.pick (fun x -> if x = 2 then Some 7 else None) (src 3)))
  line "tryPick" (fun () -> printf " %d" (Option.defaultValue 0 (Seq.tryPick (fun x -> if x = 2 then Some 7 else None) (src 3))))
  line "tryHead" (fun () -> printf " %d" (Option.defaultValue 0 (Seq.tryHead (src 3))))
  line "last" (fun () -> printf " %d %d" (Seq.last (src 3)) (Option.defaultValue 0 (Seq.tryLast (src 2))))
  line "length" (fun () -> printf " %d" (Seq.length (src 3)))
  line "min max" (fun () -> printf " %d %d" (Seq.min (src 3)) (Seq.max (src 3)))
  line "sumBy" (fun () -> printf " %d" (Seq.sumBy (fun x -> printf "b"; x * 2) (src 3)))
  line "fold" (fun () -> printf " %d" (Seq.fold (fun a x -> printf "f"; a + x) 0 (src 3)))
  line "foldBack" (fun () -> printf " %d" (Seq.foldBack (fun x a -> printf "f"; a - x) (src 3) 0))
  line "reduce" (fun () -> printf " %d" (Seq.reduce (fun a x -> printf "r"; a * x) (src 3)))
  line "iter" (fun () -> Seq.iter (fun x -> printf "i%d" x) (src 2); Seq.iteri (fun i x -> printf "i%d%d" i x) (src 2))
  line "toList" (fun () -> printf " %d %d" (List.length (Seq.toList (src 2))) (Array.length (Seq.toArray (src 2))))
  line "init" (fun () -> read (Seq.init 3 (fun i -> printf "f%d" i; i)))
  line "init length" (fun () -> printf "%d" (Seq.length (Seq.init 3 (fun i -> printf "f%d" i; i))))
  line "initInfinite" (fun () -> read (Seq.take 3 (Seq.initInfinite (fun i -> printf "f%d" i; i))))
  line "init skip" (fun () -> printf " %d" (Seq.head (Seq.skip 2 (Seq.initInfinite (fun i -> printf "f%d" i; i)))))
  line "init lazy" (fun () ->
    let s = Seq.init 2 (fun i -> printf "f%d" i; fun () -> i)
    printf "%d " (Seq.length s)
    for f in s do printf "[%d]" (f ()))
  line "unfold" (fun () -> read (Seq.take 2 (Seq.unfold (fun n -> printf "u%d" n; if n > 3 then None else Some (n, n + 1)) 1)))
  line "unfold all" (fun () -> read (Seq.unfold (fun n -> printf "u%d" n; if n > 2 then None else Some (n, n + 1)) 1))
  line "replicate" (fun () -> read (Seq.replicate 3 7))
  line "singleton" (fun () -> read (Seq.singleton 4); read Seq.empty)
  line "delay" (fun () -> let s = Seq.delay (fun () -> printf "d"; src 1) in printf "made "; read s; read s)
  line "range" (fun () -> read (Seq.take 2 (seq { 1 .. 1000000000 })); read (seq { 5 .. -2 .. 1 }))
  line "range operands" (fun () ->
    let s = seq { tick "a" 1 .. tick "b" 1 .. tick "c" 2 }
    printf "made "
    read s
    read s)
  line "range step" (fun () -> for x in seq { 0.5 .. 0.5 .. 1.5 } do printf "[%.1f]" x)
  line "nested" (fun () ->
    let s = seq {
      printf "start "
      let a = 1
      yield a
      if a = 1 then
        printf "then "
        yield 2
      match a with
      | 1 -> yield! src 2
      | _ -> ()
      let mutable n = 0
      printf "end " }
    printf "made "
    read s)
  line "while" (fun () ->
    let n = ref 0
    let s = seq { while (printf "c"; n.Value < 2) do
                    n.Value <- n.Value + 1
                    yield n.Value }
    read s)
  line "list" (fun () -> printf "%A" [for x in src 2 do
                                        printf "b"
                                        yield x])
  line "list yield!" (fun () -> printf "%A" [yield! src 2
                                             printf "b"
                                             yield 9])
  line "array" (fun () -> printf "%A" [| for x in src 2 -> x |])
  0
