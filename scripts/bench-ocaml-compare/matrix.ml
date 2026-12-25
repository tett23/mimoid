let size = 300
let make f = Array.init size (fun i -> Array.init size (fun j -> f i j))
let a = make (fun i j -> i + j) and b = make (fun i j -> i - j)
let product a b = make (fun i j ->
  let sum = ref 0 in
  for k = 0 to size - 1 do sum := !sum + a.(i).(k) * b.(k).(j) done;
  !sum)
let () = let c = product (product a b) b in
  let sum = ref 0 in
  Array.iter (Array.iter (fun x -> sum := (!sum + x) mod 1000003)) c; print_int !sum
