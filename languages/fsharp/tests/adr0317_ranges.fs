module Main
let zero = List.length ([]: int list)
let nan = 0.0 / float zero
let inf = 1.0 / float zero
let show name f = printfn "%s: %s" name (try f () with e -> "ArgumentException " + Errors.message e)
[<EntryPoint>]
let main _ =
  show "step 0" (fun () -> sprintf "%A" [1 .. zero .. 3])
  show "step 0.0" (fun () -> sprintf "%A" [1.0 .. float zero .. 3.0])
  show "step nan" (fun () -> sprintf "%A" [1.0 .. nan .. 3.0])
  show "first nan" (fun () -> sprintf "%A" [nan .. 1.0 .. 3.0])
  show "last nan" (fun () -> sprintf "%A" [1.0 .. 1.0 .. nan])
  show "all nan" (fun () -> sprintf "%A" [nan .. nan .. nan])
  show "nan 0" (fun () -> sprintf "%A" [nan .. 0.0 .. nan])
  show "inf" (fun () -> sprintf "%A" [inf .. 1.0 .. inf])
  show "tiny" (fun () -> sprintf "%A" [1e20 .. 1.0 .. 1e21])
  show "same 0" (fun () -> sprintf "%A" [1.0 .. 0.0 .. 1.0])
  show "wrong way" (fun () -> sprintf "%A %A" [1.0 .. -0.3 .. 3.0] [3.0 .. 0.3 .. 1.0])
  show "f32" (fun () -> sprintf "%A %A" (List.map float [0.0f .. 0.1f .. 0.5f]) (List.map float [1.5f .. 4.0f]))
  show "last" (fun () -> sprintf "%d %d" (List.length [0.0 .. 0.1 .. 0.7]) (List.length [0.0 .. 0.1 .. 2.0]))
  show "u" (fun () -> sprintf "%A %A" [18446744073709551613UL .. 18446744073709551615UL] [250uy .. 2uy .. 255uy])
  show "i64" (fun () -> sprintf "%A" [-9223372036854775808L .. 9223372036854775807L .. 9223372036854775807L])
  show "sb" (fun () -> sprintf "%A" [127y .. -100y .. -128y])
  show "char" (fun () -> sprintf "%A %A" ['a' .. 'e'] ['c' .. 'a'])
  for i in 3 .. -1 .. 1 do printf "%d " i
  for x in 0.5 .. 0.5 .. 2.0 do printf "%.1f " x
  for c in 'x' .. 'z' do printf "%c" c
  for i in seq { 1 .. 3 } do printf " %d" i
  for i = 3 to 1 do printf "no"
  printfn ""
  for i in 2147483646 .. 2147483647 do printf "%d " i
  for i in -2147483647 .. -1 .. -2147483648 do printf "%d " i
  printfn ""
  printfn "%A %A %A" [1 .. 3] [1 .. 2 .. 9] [10 .. -3 .. 1]
  printfn "%A %A" [3 .. 1] [1 .. 3 .. 1]
  printfn "%A %A" [1.5 .. 4.0] [5.0 .. -1.5 .. 0.0]
  printfn "%A %A" [0.0 .. 0.1 .. 0.3] [| 1 .. 3 |]
  let items xs =
    let mutable n = 0
    for x in xs do n <- n + 1
    n
  printfn "%d %d %d" (items [1; 2]) (items [| 1 |]) (items "abc")
  for Some x in [Some 1; None; Some 3] do printf "%d " x
  for (a, b) in [| (1, 2); (3, 4) |] do printf "%d " (a * b)
  for c in "a\u3042\U0001F600" do printf "%d " (int c)
  printfn ""
  0
