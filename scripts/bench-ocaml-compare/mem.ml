let l = List.init 1000 (fun i -> i * 3)
let rec go i n = if i = 0 then n else go (i - 1) (if List.mem (i mod 3000) l then n + 1 else n)
let () = print_int (go 20_000 0)
