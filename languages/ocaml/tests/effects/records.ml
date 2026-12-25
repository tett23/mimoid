open Effect
open Effect.Deep

type _ Effect.t += Ask : int Effect.t | Num : int -> int Effect.t

let show f =
  print_int (f ());
  print_newline ()

(* `exnc` gets the exceptions of the computation, also after a clause resumes it, but not those of
   the clauses and of `retc`. *)
let caught f =
  match_with f ()
    { retc = (fun x -> if x = 5 then raise Exit else x + 1);
      exnc = (function Not_found -> 50 | Exit -> 60 | e -> raise e);
      effc = (fun (type a) (e : a Effect.t) ->
        match e with
        | Ask -> Some (fun (k : (a, _) continuation) -> continue k 4)
        | Num 0 -> Some (fun _ -> raise Not_found)
        | _ -> None) }

let () =
  show (fun () -> caught (fun () -> perform Ask));
  show (fun () -> caught (fun () -> if perform Ask = 4 then raise Not_found else 1));
  show (fun () -> try caught (fun () -> perform Ask + 1) with Exit -> 70);
  show (fun () -> try caught (fun () -> perform (Num 0)) with Not_found -> 80);
  show (fun () -> try caught (fun () -> failwith "other") with Failure _ -> 90)

(* The cases of `effc` are tried in order, with their constants, guards and other code. *)
let double x = x * 2
let limit = ref 5

let cases f =
  match_with f ()
    { retc = double;
      exnc = raise;
      effc = (fun (type a) (e : a Effect.t) ->
        match e with
        | Num 1 -> Some (fun (k : (a, _) continuation) -> continue k 100)
        | Num n when n > !limit ->
            print_string "big ";
            Some (fun (k : (a, _) continuation) ->
              limit := n;
              let r = continue k n in
              r + 1)
        | Num n ->
            let m = n * 3 in
            Some (fun (k : (a, _) continuation) ->
              if m = 9 then -9 else continue k m)
        | Ask when !limit > 5 -> None
        | Ask -> Some (fun (k : (a, _) continuation) -> continue k 7)
        | _ -> None) }

let () =
  show (fun () -> cases (fun () -> perform (Num 1)));
  show (fun () -> cases (fun () -> perform (Num 2) + perform Ask));
  show (fun () -> cases (fun () -> perform (Num 3)));
  show (fun () -> cases (fun () -> perform (Num 6) + perform (Num 6)));
  show (fun () -> caught (fun () -> cases (fun () -> perform Ask + perform (Num 8))))

(* A clause may use the name of the continuation without resuming it. *)
let () =
  show (fun () ->
    try_with (fun () -> perform Ask) ()
      { effc = (fun (type a) (e : a Effect.t) ->
          match e with
          | Ask ->
              Some (fun (k : (a, _) continuation) ->
                let continue _ x = x * 2 in
                continue k 9)
          | _ -> None) })

(* A clause may use the operation. *)
let () =
  show (fun () ->
    try_with (fun () -> perform (Num 4)) ()
      { effc = (fun (type a) (e : a Effect.t) ->
          let number (type b) (e : b Effect.t) = match e with Num n -> n | _ -> 0 in
          match e with
          | Num _ -> Some (fun (k : (a, _) continuation) -> number e * 10)
          | _ -> None) })
