(* Continuation-passing style, and a map through a functor. *)
let rec fib n k = if n < 2 then k n else fib (n - 1) (fun a -> fib (n - 2) (fun b -> k (a + b)))
module M = Map.Make (Int)
let rec fill n s m =
  if n = 0 then m
  else
    let s = ((s * 1103) + 12345) mod 65536 in
    fill (n - 1) s (M.update (s mod 2003) (function None -> Some 1 | Some c -> Some (c + 1)) m)
exception Found of int
let find p m = try M.iter (fun k v -> if p k v then raise (Found k)) m; -1 with Found k -> k
let () =
  Printf.printf "%d\n" (fib 24 (fun x -> x));
  let m = fill 20000 7 M.empty in
  Printf.printf "%d\n" (M.fold (fun k v a -> ((a * 3) + (k * v)) mod 1000003) m 0);
  let s = ref 0 in
  for i = 1 to 200 do s := !s + find (fun k v -> k > i * 5 && v > 9) m done;
  Printf.printf "%d\n" !s
