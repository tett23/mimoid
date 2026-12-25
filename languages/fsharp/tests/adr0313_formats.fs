module Main
open Errors

let zero = List.length ([]: int list)
let minus = zero - 1

let twice (f: int -> string) = f 255 + f -255

[<EntryPoint>]
let main _ =
  printfn "%x %X %o %B" 255 255 8 5
  printfn "%x %x %x" minus (int64 minus) (sbyte minus)
  printfn "%X %X %X %X" (byte minus) (int16 minus) (uint16 minus) (uint64 minus)
  printfn "%o %o %o %o" minus (int64 minus) (sbyte minus) (int16 minus)
  printfn "%B %B %B" minus (int64 minus) (-128y + sbyte zero)
  printfn "%u %u %u %u" minus (int64 minus) (sbyte minus) (int16 minus)
  printfn "%u %u %d %i" (uint64 minus) (uint32 minus) (uint64 minus) (uint64 minus)
  printfn "%x %o %B %u" zero zero zero zero
  printfn "%x %x %o" -2147483648 -9223372036854775808L -9223372036854775808L
  printfn "%d|%5d|%-5d|%05d|%+d|% d" 42 42 42 42 42 42
  printfn "%d|%5d|%-5d|%05d|%+d|% d" -42 -42 -42 -42 -42 -42
  printfn "%-05d|%+5d|%-+5d|%+05d|% 05d|%- 5d|" 42 42 42 42 42 42
  printfn "%-05d|%+5d|%-+5d|%+05d|% 05d|%- 5d|" -42 -42 -42 -42 -42 -42
  printfn "%5x|%-5x|%05x|%+x|% x|%+05x|%-05x|" 255 255 255 255 255 255 255
  printfn "%5X|%-5X|%05X|%+X|% X|%+05X|" -1y -1y -1y -1y -1y -1y
  printfn "%5o|%-5o|%05o|%+o|% o|%+05o|" 8 8 8 8 8 8
  printfn "%5B|%-5B|%05B|%+B|% B|%+05B|%-05B|" 5 5 5 5 5 5 5
  printfn "%12u|%-12u|%012u|%+u|% u|" minus minus minus minus minus
  printfn "%5u|%-5u|%05u|%+u|% u|%+05u|" 7 7 7 7 7 7
  printfn "%25d|%-25d|%025d|%+d|" (uint64 minus) (uint64 minus) (uint64 minus) (uint64 minus)
  printfn "%c%5c|%-5c|" 'a' 'b' 'c'
  printfn "%5s|%-5s|%1s|" "ab" "ab" "ab"
  printfn "%6b|%-6b|%b|" true false true
  printfn "%*d|%-*d|%0*d|%*s|%*x|" 5 42 5 42 5 42 5 "ab" 6 255
  printfn "%*.*f|%.*f|%0*.1f|" 8 2 3.14159 1 2.55 7 -2.5
  printfn "%5d%%|%%|100%%" 7
  printfn "%s" (twice (sprintf "%x "))
  printfn "%s" ((sprintf "%d-%s" 3) "a")
  let f = sprintf "%*d|%s"
  printfn "%s %s" (f 5 42 "a") (f 3 7 "b")
  List.iter (printfn "<%4x>") [ 1; -1 ]
  [ 10; 20 ] |> List.map (sprintf "%B") |> String.concat "," |> printfn "%s"
  printf "%d" 1
  printf "-%s-" "a"
  printf "b\n"
  let g = printf "%d,%d;"
  g 1 2
  g 3 4
  printfn ""
  printfn "%s" (try sprintf "%*d" minus 42 with e -> message e)
  printfn "%s" (try sprintf "%*x" (minus - 4) 42 with e -> message e)
  printfn "%s" (try sprintf "%*s" minus "a" with e -> message e)
  printfn "%s" (try sprintf "%-*d" minus 42 with e -> message e)
  0
