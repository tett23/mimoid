module Main
open Errors

/// The values here are not constants, so that nothing is computed when the program is compiled.
let zero = List.length ([]: int list)
let minus = zero - 1

let show (name: string) (f: unit -> string) =
  let shown = try f () with e -> message e
  printfn "%s: %s" name shown

let widths () =
  let max32, min32 = 2147483647 + zero, -2147483648 + zero
  printfn "%d %d %d %d" (max32 + 1) (min32 - 1) (max32 * 2) (-min32)
  printfn "%d %d" (100000 * (100000 + zero)) (max32 * max32)
  let max8, min8 = 127y + sbyte zero, -128y + sbyte zero
  printfn "%d %d %d %d %d" (max8 + 1y) (min8 - 1y) (max8 * max8) (-min8) (min8 / sbyte minus)
  printfn "%d" (min8 % sbyte minus)
  let max8u = 255uy + byte zero
  printfn "%d %d %d %d" (max8u + 1uy) (byte zero - 1uy) (max8u * max8u) (200uy + (max8u - 155uy))
  let max16, min16 = 32767s + int16 zero, -32768s + int16 zero
  printfn "%d %d %d %d %d" (max16 + 1s) (min16 - 1s) (max16 * 3s) (-min16) (min16 / int16 minus)
  let max16u = 65535us + uint16 zero
  printfn "%d %d %d" (max16u + 1us) (uint16 zero - 1us) (max16u * max16u)
  let max32u = 4294967295u + uint32 zero
  printfn "%d %d %d %d" (max32u + 1u) (uint32 zero - 1u) (max32u * max32u) (max32u / 2u)
  let max64, min64 = 9223372036854775807L + int64 zero, -9223372036854775808L + int64 zero
  printfn "%d %d %d %d" (max64 + 1L) (min64 - 1L) (max64 * 3L) (-min64)
  let max64u = 18446744073709551615UL + uint64 zero
  printfn "%d %d %d" (max64u + 2UL) (uint64 zero - 1UL) (max64u * max64u)
  printfn "%d %d %d %d" (max64u / 10UL) (max64u % 10UL) (max64u / (max64u - 1UL)) (max64u >>> 1)
  printfn "%b %b %b %b" (max64u > 1UL) (max64u < 1UL) (max64u >= 1UL) (max64u <= 1UL)
  printfn "%d %d %b" (max max64u 1UL) (min max64u 1UL) (compare max64u 1UL > 0)
  printfn "%d %d" (int ('a' + 'b')) (int ('\uffff' + '\002'))
  printfn "%d %d %d %d" (1 <<< 32 + zero) (1uy <<< 8 + zero) (1L <<< 64 + zero) (1 <<< 31 + zero)
  let mutable hash = 17
  for i in 1 .. 20 do hash <- hash * 31 + i
  printfn "%d" hash
  printfn "%d" (List.fold (fun h x -> h * 16777619 ^^^ x) -2128831035 [ 1; 2; 3 ])

let conversions () =
  let x = 300 + zero
  printfn "%d %d %d %d" (sbyte x) (byte x) (int16 (x * 1000)) (uint16 (x * 1000))
  printfn "%d %d %d" (uint32 minus) (uint64 minus) (int64 minus)
  printfn "%d %d %d" (int 4294967295u) (int 18446744073709551615UL) (int 'a')
  printfn "%d %d %d %d" (int8 x) (uint8 x) (int32 x) (uint minus)
  printfn "%d %d" (int (char 65601)) (int (char -1))
  printfn "%d %d" (nativeint x) (unativeint x)
  let floats =
    [ 300.0; -1.0; 3e10; -3e10; 1e30; -1e30; 0.0 / 0.0; 1.0 / 0.0; 4294967295.0; 9.3e18; 1.8446744073709552e19;
      -0.5; 65536.5; 2147483648.0; 9007199254740993.0 ]
  for d in floats do
    printfn "%d %d %d %d %d %d" (sbyte d) (byte d) (int16 d) (uint16 d) (int d) (uint32 d)
    printfn "%d %d %d %d %d" (int64 d) (uint64 d) (nativeint d) (unativeint d) (int (char d))
  printfn "%d %d" (int 2.9f) (byte 300.5f)
  let large = 18446744073709551615UL - uint64 zero
  printfn "%s %s" (string (float large)) (string (float (large - 1023UL)))
  printfn "%s %s %s" (string (float (large - 1024UL))) (string (double 'a')) (string (float 9223372036854775808UL))
  printfn "%A" (List.map byte [ 1; 256; 511 ])
  printfn "%A" (List.map int64 [ 1.5; -2.5 ])

let failures () =
  let i, l = -2147483648 + zero, -9223372036854775808L + int64 zero
  show "7 / 0" (fun () -> string (7 / zero))
  show "7 % 0" (fun () -> string (7 % zero))
  show "7uy / 0" (fun () -> string (7uy / byte zero))
  show "7UL % 0" (fun () -> string (7UL % uint64 zero))
  show "int / -1" (fun () -> string (i / minus))
  show "int % -1" (fun () -> string (i % minus))
  show "int / literal" (fun () -> string (i / -1))
  show "int64 / -1" (fun () -> string (l / int64 minus))
  show "int64 % -1" (fun () -> string (l % int64 minus))
  show "abs int" (fun () -> string (abs i))
  show "abs sbyte" (fun () -> string (abs (-128y + sbyte zero)))
  show "abs int64" (fun () -> string (abs l))
  show "unused" (fun () ->
    let unused = 7 / zero
    "not here")
  printfn "%d %d %d %d" (7 / -2) (-7 / 2) (-7 % 2) (7 % -2)

let indexes () =
  let xs, ys, s = [| 1; 2 |], [ 1; 2 ], "abc"
  let none: int[] = [||]
  printfn "%d %d %d" xs.[1] ys.[1] (int s.[2])
  show "array 2" (fun () -> string (xs.[2 + zero]))
  show "array -1" (fun () -> string (xs.[minus]))
  show "empty" (fun () -> string (none.[zero]))
  show "string 3" (fun () -> string (int s.[3 + zero]))
  show "string -1" (fun () -> string (int s.[minus]))
  show "list 2" (fun () -> string (ys.[2 + zero]))
  show "list -1" (fun () -> string (ys.[minus]))
  show "Array.get" (fun () -> string (Array.get xs 5))
  show "Array.item" (fun () -> string (Array.item 5 xs))
  show "Array.set" (fun () ->
    Array.set xs 5 1
    "not here")
  show "List.item" (fun () -> string (List.item 5 ys))
  show "List.item -1" (fun () -> string (List.item minus ys))
  show "Seq.item" (fun () -> string (Seq.item 5 ys))
  show "Seq.item 2" (fun () -> string (Seq.item 2 ys))
  show "Seq.item -1" (fun () -> string (Seq.item minus ys))
  Array.set xs 1 9
  printfn "%d" xs.[1]

[<EntryPoint>]
let main _ =
  widths ()
  conversions ()
  failures ()
  indexes ()
  0
