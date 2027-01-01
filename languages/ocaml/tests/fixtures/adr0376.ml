let classify k =
  try k () with
  | Scanf.Scan_failure _ -> "Scan_failure"
  | End_of_file -> "End_of_file"
  | Failure _ -> "Failure"

let date_result a b c d e f g =
  Printf.sprintf "%s %d %s %d %d %d %d" a b c d e f g

let imf date =
  Scanf.sscanf date "%3s, %2u %3s %4u %2u:%2u:%2u GMT%!" date_result

let rfc850 date =
  Scanf.sscanf date "%[A-Za-z], %2u-%3s-%2u %2u:%2u:%2u GMT%!" date_result

let asctime date =
  Scanf.sscanf date "%3s %3s %2u %2u:%2u:%2u %4u%!"
    (fun weekday month day hours minutes seconds year ->
      date_result weekday day month year hours minutes seconds)

let check name k = Printf.printf "%s\t%s\n" name (classify k)

let () =
  check "imf" (fun () -> imf "Sun, 06 Nov 1994 08:49:37 GMT");
  check "rfc850" (fun () -> rfc850 "Sunday, 06-Nov-94 08:49:37 GMT");
  check "asctime" (fun () -> asctime "Sun Nov  6 08:49:37 1994");
  check "whitespace-width" (fun () -> imf "Sun,6\tNov 1994\n08:49:37 GMT");
  check "width-reads-punctuation" (fun () -> imf "S,6 Nov 1994 08:49:37 GMT");
  check "gmt-mismatch" (fun () -> imf "Sun, 06 Nov 1994 08:49:37 UTC");
  check "trailing-byte" (fun () -> asctime "Sun Nov  6 08:49:37 1994x");
  check "truncated" (fun () -> imf "Sun,");
  check "range-empty" (fun () -> Scanf.sscanf "!" "%[A-Za-z]!" ((fun s -> "[" ^ s ^ "]")));
  check "string-empty" (fun () -> Scanf.sscanf "" "%3s%!" ((fun s -> "[" ^ s ^ "]")));
  check "callback-failure" (fun () -> Scanf.sscanf "12" "%2u%!" (fun _ -> failwith "callback"));
  check "unsigned-width-exact" (fun () -> Scanf.sscanf "12_3" "%4u%!" string_of_int);
  check "unsigned-width-over" (fun () -> Scanf.sscanf "12_34" "%4u%!" string_of_int);
  check "unsigned-negative" (fun () -> Scanf.sscanf "-1" "%2u%!" string_of_int)
