let rec build i seed l = if i = 0 then l else build (i - 1) ((seed * 1103 + 12345) mod 1048573) (seed :: l)
let () = print_int (List.fold_left (fun a x -> (a * 31 + x) mod 1000003) 0 (List.sort compare (build 1_000_000 1 [])))
