module Main
open Errors

let show (name: string) (s: string) (f: string -> string) =
  let shown = try f s with e -> message e
  printfn "%s [%s]: %s" name s shown

let integers =
  [ "12"; " 12 "; "0x1F"; "0X1f"; "-0x1F"; "0b101"; "0o17"; "12abc"; "2147483647"; "2147483648"; "-2147483648"
    "-2147483649"; ""; "-"; "+5"; "+0x5"; "0x"; "0xZ"; "0b2"; "0o8"; "0b"; "0xFFFFFFFF"; "0x100000000"; "1_000"; "_1_"
    "- 5"; "1 2"; "99999999999999999999"; "99999999999999999999x"; "0xFFFFFFFFFFFFFFFFF"; "0x12345678901234567Z"; "-0"
    "0b11111111111111111111111111111111111111111111111111111111111111111"; "0o7777777777777777777777777"; "\t7\n"; "--5"
    "0b "; "00012"; "\u00a012\u3000"; "-0x80000000"; "0x80000000"; "255"; "256"; "-1"; "127"; "128"; "-128"; "-129"
    "0xFF"; "0x80"; "32768"; "65535"; "65536"; "4294967295"; "4294967296"; "9223372036854775807"; "9223372036854775808"
    "-9223372036854775808"; "-9223372036854775809"; "18446744073709551615"; "18446744073709551616"; "0xFFFFFFFFFFFFFFFF"
    "0b1012"; "-0b11"; "-0o7"; "0b-1"; "0x-1"; "0b+1"; "0b1111 1"; "0x 1"; "0x1 "; "+"; "_"; "0_x1"; "1\000\000"; "1\0002" ]

let floats =
  [ "1.5"; " 1.5 "; "1."; ".5"; "."; ""; "1e5"; "1e"; "1e+"; "1E-3"; "1e400"; "-1e400"; "1e-400"; "-1e-400"; "nan"; "NaN"
    "+NaN"; "-NaN"; "Infinity"; "-infinity"; "+Infinity"; "inf"; "1,000"; "1_0.5"; "0x10"; "1.5f"
    "1e99999999999999999999"; "0e99999999999999999999"; "1e-99999999999999999999"; "9007199254740993"
    "2.4703282292062328e-324"; "2.4703282292062327e-324"; "1.7976931348623159e308"; "1.7976931348623157e308"; "-0"; "+1.5"
    "- 1"; "1 5"; "12"; "\t1\n"; "\u221e"; "0.1"; "123456789012345678901234567890"; "_"; "\u00a01"; "1.5e3.2"; "8.5e+02"
    "NaN "; "1\000"; "+"; "e5"; "1.e2"; "2.2250738585072011e-308" ]

[<EntryPoint>]
let main _ =
  for s in integers do
    show "sbyte" s (fun s -> string (sbyte s))
    show "byte" s (fun s -> string (byte s))
    show "int16" s (fun s -> string (int16 s))
    show "uint16" s (fun s -> string (uint16 s))
    show "int" s (fun s -> string (int s))
    show "uint32" s (fun s -> string (uint32 s))
    show "int64" s (fun s -> string (int64 s))
    show "uint64" s (fun s -> string (uint64 s))
    show "nativeint" s (fun s -> string (nativeint s))
    show "unativeint" s (fun s -> string (unativeint s))
  for s in floats do show "float" s (fun s -> string (float s))
  for s in [ "a"; ""; "ab"; "\u00e9"; "\uffff"; "\U0001F600" ] do show "char" s (fun s -> string (int (char s)))
  printfn "%b %b" (float "1.5" = 1.5) (float "0.1" + float "0.2" = 0.1 + 0.2)
  printfn "%A" (List.map int [ "1"; " 2" ])
  0
