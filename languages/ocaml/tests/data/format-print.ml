(* ocaml format-print.ml > format-print.out, with OCaml 5.5.2 *)
let ppf = Format.str_formatter
let written () = Format.flush_str_formatter ()

let float x =
  Format.pp_print_float ppf x;
  print_string (written ());
  print_char ' ';
  print_float x;
  print_char ' ';
  print_endline (string_of_float x)

let () =
  List.iter float
    [ 0.; -0.; 1.; -1.; 3.; 100.; 2.5; -1.5; 0.1; 0.3; 1. /. 3.; 2. /. 3.;
      123456789012.; 1234567890123.; 999999999999.5; 1e15; 1e22; 0.0001; 0.00001;
      5e-324; 2.2250738585072014e-308; 1.7976931348623157e308; 3.14159265358979312;
      infinity; neg_infinity; nan ]

(* A literal, a sum, an argument of a function, and the function as a value. *)
let half x = x /. 2.
let print = Format.pp_print_float
let () =
  Format.pp_print_float ppf 2.75;
  Format.pp_print_char ppf ' ';
  Format.pp_print_float ppf (0.25 +. 0.5);
  Format.pp_print_char ppf ' ';
  Format.pp_print_float ppf (half 5.);
  Format.pp_print_char ppf ' ';
  print ppf 7.125;
  print_endline (written ());
  Format.pp_print_list ~pp_sep:(fun f () -> Format.pp_print_string f ";")
    Format.pp_print_float ppf [1.; 1.5; 1e-7];
  print_endline (written ());
  prerr_float 1.5

let () =
  List.iter
    (fun n -> Format.pp_print_int ppf n; Format.pp_print_char ppf ' '; print_string (written ());
      print_int n; print_endline (" " ^ string_of_int n))
    [0; 7; -1; 1234567; -1234567; 4611686018427387903; -4611686018427387904];
  List.iter
    (fun c -> Format.pp_print_char ppf c; print_string (written ()); print_char c;
      print_newline ())
    ['a'; ' '; '\n'; '\t'; '"'; '\''; '\\'; '~'; '\200'; '\255'];
  List.iter
    (fun b -> Format.pp_print_bool ppf b; print_endline (written () ^ " " ^ string_of_bool b))
    [true; false]
