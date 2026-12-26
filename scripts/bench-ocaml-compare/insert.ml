let rec insert x = function
  | [] -> [x]
  | y :: ys as l -> if x <= y then x :: l else y :: insert x ys
let rec build i seed l =
  if i = 0 then l else build (i - 1) ((seed * 1103 + 12345) mod 65521) (insert seed l)
let () = print_int (List.fold_left (fun a x -> (a * 31 + x) mod 1000003) 0 (build 8000 1 []))
