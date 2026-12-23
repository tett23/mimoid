(* Higher-order functions of List, closures kept in lists, and partial applications. *)
let compose fs = List.fold_right (fun f g -> fun x -> f (g x)) fs (fun x -> x)
let add a b c = (a * 3 + b * 5 + c) mod 1009
let work k =
  let h = compose [ (fun x -> x + 1); (fun x -> x * 2); add k 7 ] in
  let l = List.init 40 (fun i -> i + k) in
  List.fold_left (fun a x -> (a * 7 + x) mod 1000003) 0
    (List.filter (fun x -> x mod 3 <> 0) (List.map h l))
let () =
  let s = ref 0 in
  for i = 1 to 5000 do s := (!s + work i) mod 1000003 done;
  Printf.printf "%d\n" !s
