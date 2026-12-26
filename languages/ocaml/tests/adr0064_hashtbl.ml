type k = K of int * string | Z
let () =
  let t = Hashtbl.create 1 in
  for i = 1 to 50 do Hashtbl.add t (K (i, string_of_int i)) i done;
  Hashtbl.replace t Z 7; Hashtbl.add t (K (3,"3")) 33; Hashtbl.remove t (K (4,"4"));
  Hashtbl.iter (fun k v -> match k with Z -> print_string "Z " | K (a,_) -> Printf.printf "%d=%d " a v) t;
  print_newline ();
  print_int (Hashtbl.length t); print_int (List.length (Hashtbl.find_all t (K (3,"3"))));
  let s = Hashtbl.stats t in Printf.printf " %d %d\n" s.Hashtbl.num_buckets s.Hashtbl.max_bucket_length;
  Hashtbl.filter_map_inplace (fun _ v -> if v mod 2 = 0 then None else Some (v+1)) t;
  print_int (Hashtbl.fold (fun _ v a -> v + a) t 0); let u = Hashtbl.copy t in Hashtbl.reset t; print_int (Hashtbl.length u); print_int (Hashtbl.length t); print_newline ();
  print_int (Obj.size (Obj.repr (1,2,3))); print_int (Obj.size (Obj.repr "12345678")); print_int (Obj.size (Obj.repr [|1;2|])); print_int (Obj.size (Obj.repr (K (1,"")))); print_newline ()

module T = Hashtbl.Make (struct type t = int let equal a b = a = b let hash x = x land 1023 end)
let () =
  let t = T.create 4 in
  for i = 1 to 20 do T.add t i (i*i) done;
  T.replace t 3 0; T.remove t 5;
  T.iter (fun k v -> Printf.printf "%d:%d " k v) t;
  let u = T.of_seq (List.to_seq [1,"a";2,"b"]) in
  print_endline (T.find u 2); print_int (T.length t); print_newline ()
module H = MoreLabels.Hashtbl.Make (struct type t = string let equal = String.equal let hash s = String.length s end)
let () = let t = H.create 3 in H.add t ~key:"a" ~data:1; H.add t ~key:"bc" ~data:2;
  H.iter ~f:(fun ~key ~data -> Printf.printf "%s=%d " key data) t; print_endline ""
