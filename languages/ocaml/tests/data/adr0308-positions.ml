(* The expected output is that of ocamlopt 5.5.2. *)
let show name f =
  try f () with Match_failure (f, l, c) -> Printf.printf "%s %s %d %d\n" name f l c

let three () = 3
let none () : int option = None
let one = 1
type r = { m : int }

let () = show "match" (fun () -> match three () with 1 -> ())
let () = show "parentheses" (fun () -> ignore (one + (match three () with 1 -> 0)))
let () = show "outermost" (fun () -> ignore (one + ( ( match three () with 1 -> 0))))
let () = show "begin" (fun () -> ignore (one + begin match three () with 1 -> 0 end))
let () = show "constraint" (fun () -> ignore (one + (match three () with 1 -> 0 : int)))
let () = show "sequence" (fun () -> (ignore 1; match three () with 1 -> ()))
let () = show "attribute" (fun () -> ignore (one + ((match three () with 1 -> 1) [@a])))
let () = show "guard" (fun () -> match three () with 3 when one = 2 -> ())
let () = show "exception" (fun () -> match three () with 1 -> () | exception Not_found -> ())
let () = show "bytes" (fun () -> ignore "日本語"; match three () with 1 -> ())

let f1 = function 1 -> ()
let () = show "function" (fun () -> f1 (three ()))
let f2 y = function 1 -> y
let () = show "function after a parameter" (fun () -> f2 () (three ()))
let () = show "function in parentheses" (fun () -> (function 1 -> ()) (three ()))
let () = show "function in fun" (fun () -> (fun y -> function 1 -> y) () (three ()))
let () = show "local function" (fun () -> let g = function 1 -> () in g (three ()))

let () = show "let" (fun () -> let Some x = none () in ignore x)
let () = show "let in parentheses" (fun () -> (let Some x = none () in ignore x))
let () = show "let of a number" (fun () -> let 1 = three () in ())
let () = show "let with a type" (fun () -> let (1 : int) = three () in ())
let () = show "let of a record" (fun () -> let { m = 1 } = { m = three () } in ())
let () = show "let and" (fun () -> let x = 1 and Some y = none () in ignore (x + y))
let () = show "let with an attribute" (fun () -> let[@a] Some x = none () in ignore x)
let () = show "let of a list" (fun () -> let x :: _ = List.tl [ 1 ] in ignore x)

let f3 1 = ()
let () = show "parameter" (fun () -> f3 (three ()))
let f4 y (1 as z) = ignore (y + z)
let () = show "second parameter" (fun () -> f4 1 (three ()))
let f5 ~a:(1) = ()
let () = show "labelled parameter" (fun () -> f5 ~a:(three ()))
let () = show "parameter of fun" (fun () -> (fun (Some x) -> ignore x) (none ()))
let () = show "parameter of a local function" (fun () -> let g 1 = () in g (three ()))

let Some last = none ()
