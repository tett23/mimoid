open Effect
open Effect.Deep

type _ Effect.t += Ask : int Effect.t | Tell : string -> unit Effect.t

let answer (n : int) f =
  match_with f ()
    { retc = (fun x -> x + 1);
      exnc = raise;
      effc = (fun (type a) (e : a Effect.t) ->
        match e with
        | Ask -> Some (fun (k : (a, _) continuation) -> continue k n)
        | _ -> None) }

let tell f =
  try_with f ()
    { effc = (fun (type a) (e : a Effect.t) ->
        match e with
        | Tell s ->
            Some (fun (k : (a, _) continuation) ->
              print_endline ("> " ^ s);
              let r = continue k () in
              print_endline ("< " ^ s);
              r)
        | _ -> None) }

let stop f =
  try_with f ()
    { effc = (fun (type a) (e : a Effect.t) ->
        match e with
        | Ask -> Some (fun (_ : (a, _) continuation) -> -1)
        | _ -> None) }

let rec sum n = if n = 0 then 0 else perform Ask + sum (n - 1)

let () =
  print_int (answer 10 (fun () -> perform Ask + perform Ask));
  print_newline ();
  print_int (answer 3 (fun () -> sum 5));
  print_newline ();
  print_int (tell (fun () -> perform (Tell "a"); perform (Tell "b"); 7));
  print_newline ();
  print_int (answer 2 (fun () -> tell (fun () -> perform (Tell "in"); perform Ask * 4)));
  print_newline ();
  print_int (stop (fun () -> print_endline "before"; let n = perform Ask in print_endline "after"; n));
  print_newline ()
