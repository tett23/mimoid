let same x y = x = y
let rec go i n = if i = 0 then n else go (i - 1) (if same (i land 7) 3 then n + 1 else n)
let () = print_int (go 100_000_000 0)
