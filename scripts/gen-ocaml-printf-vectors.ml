(* Write the tables that languages/ocaml/tests/adr0256.rs compares with (ADR 0256).
   usage, with OCaml 5.5.2: ocaml scripts/gen-ocaml-printf-vectors.ml languages/ocaml/tests/data *)

open CamlinternalFormat

let () = if Sys.ocaml_version <> "5.5.2" then failwith "OCaml 5.5.2 is needed"

(* [Printf.sprintf format args], or [None] if the compiler rejects [format]. *)
let sprintf format args =
  match fmt_ebb_of_string ~legacy_behavior:false format with
  | exception Failure _ -> None
  | Fmt_EBB fmt ->
    let finish acc =
      let b = Buffer.create 64 in
      strput_acc b acc;
      Buffer.contents b in
    let apply f x = (Obj.obj f : Obj.t -> Obj.t) x in
    let r = List.fold_left apply (Obj.repr (make_printf finish End_of_acc (Obj.magic fmt))) args in
    Some (Obj.obj r : string)

(* A value and its source. *)
let v src x = (src, Obj.repr x)

(* The values of each conversion for the two lines of a format. *)
let conversions =
  let ints c a b = [ (c, [a], [b]) ] in
  let signed c = ints c (v "42" 42) (v "(-1234567)" (-1234567)) in
  let unsigned c = ints c (v "255" 255) (v "0" 0) in
  let bases = ["d"; "i"; "u"; "x"; "X"; "o"] in
  let wide c a b = List.concat_map (fun base -> ints (c ^ base) a b) bases in
  let floats c = ints c (v "2.5" 2.5) (v "(-1234.5678)" (-1234.5678)) in
  let f () x = "<" ^ x ^ ">" and t () = "T" in
  List.concat
    [ signed "d"; signed "i"; unsigned "u"; unsigned "x"; unsigned "X"; unsigned "o";
      wide "l" (v "1234567l" 1234567l) (v "(-7l)" (-7l));
      wide "n" (v "1234567n" 1234567n) (v "(-7n)" (-7n));
      wide "L" (v "1234567L" 1234567L) (v "(-7L)" (-7L));
      ints "s" (v "\"a\\\"b\"" "a\"b") (v "\"\"" "");
      ints "S" (v "\"a\\\"b\"" "a\"b") (v "(String.make 2 '\\200')" (String.make 2 '\200'));
      ints "c" (v "'Z'" 'Z') (v "'\"'" '"');
      ints "C" (v "'\\n'" '\n') (v "'\\''" '\'');
      ints "b" (v "true" true) (v "false" false);
      ints "B" (v "true" true) (v "false" false);
      List.concat_map floats ["f"; "F"; "e"; "E"; "g"; "G"; "h"; "H"];
      [ ("a", [v "(fun () x -> \"<\" ^ x ^ \">\")" f; v "\"q\"" "q"], [v "(fun () x -> \"<\" ^ x ^ \">\")" f; v "\"\"" ""]);
        ("t", [v "(fun () -> \"T\")" t], [v "(fun () -> \"T\")" t]) ] ]

let flags =
  let add f fs = fs @ List.map (fun s -> s ^ f) fs in
  List.fold_right add [" "; "#"; "+"; "-"; "0"] [""]

(* Each combination of flags, a width, a precision and a conversion: the format, then the
   values and the result for each of two calls, or nothing if OCaml rejects it. *)
let write_formats oc =
  let each flag width precision (conv, a, b) =
    let format = "%" ^ flag ^ width ^ precision ^ conv in
    let line (w, p) values =
      let star src x = if String.ends_with ~suffix:"*" src then [v x (int_of_string x)] else [] in
      let paren x = if x.[0] = '-' then "(" ^ x ^ ")" else x in
      let stars = star width w @ star precision p in
      let args = List.map (fun (s, x) -> (paren s, x)) stars @ values in
      let out = sprintf format (List.map snd args) in
      Option.map (fun s -> String.concat " " (List.map fst args) ^ "\t" ^ s) out in
    match line ("9", "2") a, line ("-9", "-2") b with
    | Some a, Some b -> Printf.fprintf oc "%s\t%s\t%s\n" format a b
    | _ -> Printf.fprintf oc "%s\n" format in
  List.iter (fun f ->
    List.iter (fun w ->
      List.iter (fun p -> List.iter (each f w p) conversions) [""; ".3"; ".*"])
      [""; "2"; "12"; "*"])
    flags

(* The bits of a number, then the results of %.17g, %.3f, %e and %h. *)
let write_floats oc =
  let state = Random.State.make [| 256 |] in
  for i = 1 to 2000 do
    let x =
      match i mod 4 with
      | 0 -> Int64.float_of_bits (Random.State.bits64 state)
      | 1 -> Random.State.float state 2000. -. 1000.
      | 2 -> float (Random.State.int state 100_000 - 50_000) /. 16.
      | _ -> ldexp (Random.State.float state 1.) (Random.State.int state 100 - 50) in
    (* The sign of a NaN depends on the C library. *)
    let x = if Float.is_nan x then nan else x in
    Printf.fprintf oc "%016Lx %.17g %.3f %e %h\n" (Int64.bits_of_float x) x x x x
  done

let () =
  let write name f =
    Out_channel.with_open_bin (Filename.concat Sys.argv.(1) name) f in
  write "adr0256-formats.tsv" write_formats;
  write "adr0256-floats.txt" write_floats
