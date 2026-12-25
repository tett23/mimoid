module Main
open Errors

let zero = List.length ([]: int list)

let show (name: string) (f: unit -> string) =
  let shown = try f () with e -> message e
  printfn "%s: %s" name shown

let rec factorial (n: bigint) = if n = 0I then 1I else n * factorial (n - 1I)

let isEven (n: bigint) = n % 2I = 0I

[<EntryPoint>]
let main _ =
  printfn "%s" (string (2I ** 100))
  printfn "%s" (string (123456789012345678901234567890I + 1I))
  let edge = 9223372036854775807I + bigint zero
  printfn "%s %s %s" (string (edge + 1I)) (string (-edge - 2I)) (string (edge * edge))
  printfn "%s" (string (factorial 30I))
  let huge = 10I ** 100 + 7I
  printfn "%s" (string huge)
  printfn "%s %s" (string (huge / 10I ** 50)) (string (huge % 1000I))
  for x, y in [ 7I, 2I; -7I, 2I; 7I, -2I; -7I, -2I; -huge, 3I; huge, -huge ] do
    printfn "%s %s" (string (x / y)) (string (x % y))
  printfn "%b %b %b %b" (huge > edge) (huge < edge) (huge = huge + 1I) (huge <> huge)
  printfn "%b %b" (huge = 10I ** 100 + 7I) (compare edge huge < 0)
  printfn "%b %b" (isEven huge) (isEven (huge + 1I))
  printfn "%s %s %s" (string (max edge huge)) (string (min edge huge)) (string (abs (-huge)))
  printfn "%A %O %A" 12I huge [ 1I; -2I ]
  printfn "%A %A" (Some 5I) (1I, 2)
  printfn "%b %b" ([ huge; 1I ] = [ 10I ** 100 + 7I; 1I ]) ((1I, "a") < (huge, "b"))
  printfn "%A %s" (List.sort [ huge; 3I; -huge; 1I ] = [ -huge; 1I; 3I; huge ]) (string (List.sum [ huge; 1I ]))
  printfn "%s" (string (List.fold (+) 0I [ 1I; 2I; 3I ]))
  printfn "%s %s" (string (0I ** 0)) (string ((-2I) ** 63))
  // Conversions
  printfn "%s %s %s" (string (bigint -5)) (string (bigint 18446744073709551615UL)) (string (bigint -9223372036854775808L))
  printfn "%s %s %s" (string (bigint 1e23)) (string (bigint -1.5)) (string (bigint -4611686018427387904.0))
  printfn "%s" (string (bigint 1.7976931348623157e308))
  printfn "%d %d %d" (int -5I) (int64 -9223372036854775808I) (uint64 18446744073709551615I)
  printfn "%d %d" (byte 255I) (sbyte -128I)
  printfn "%s %s %s" (string (float (2I ** 80))) (string (float (-(2I ** 2000)))) (string (float -5I))
  printfn "%s %s" (string (float 9007199254740993I)) (string (float 36028797018963971I))
  show "int" (fun () -> string (int (2147483648I + bigint zero)))
  show "int64" (fun () -> string (int64 (2I ** 63)))
  show "byte" (fun () -> string (byte (256I + bigint zero)))
  show "uint64" (fun () -> string (uint64 (bigint zero - 1I)))
  show "nan" (fun () -> string (bigint (0.0 / 0.0)))
  show "infinity" (fun () -> string (bigint (1.0 / 0.0)))
  show "/ 0" (fun () -> string (7I / bigint zero))
  show "% 0" (fun () -> string (huge % bigint zero))
  show "** -1" (fun () -> string (2I ** (zero - 1)))
  0
