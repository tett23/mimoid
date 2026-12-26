let a = List.init 1000 (fun i -> i * 3)
let b = List.init 1000 (fun i -> i * 3)
let rec go i n = if i = 0 then n else go (i - 1) (if a = b then n + 1 else n)
let () = print_int (go 20_000 0)
