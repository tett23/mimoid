let d s = String.iter (fun c -> print_int (Char.code c); print_char ' ') s; print_newline ()
let () = d "\q"; d "\12"; d "\0"; d "\x9"; d "\o18"; d "\u{}"; d "\u"; d "\233\xe9\o351"; d "\u{e9}"; d "\u{1F600}"; d "\000"; d {|a\n|}; d "\é"
let () = print_int (match "\233" with "\xe9" -> 1 | _ -> 0); print_int (match "\q" with "\\q" -> 1 | _ -> 0); print_newline ()
let () = Printf.printf "\q%d\12\n" 5
let () = List.iter (fun c -> print_int (Char.code c); print_char ' ') ['\b'; '\o351'; '\233'; '\xe9'; '\n'; '\''; '\\'; '\ ']; print_newline ()
(* '\q' "\q" '\u{e9}' *)
let () = print_string "done"
