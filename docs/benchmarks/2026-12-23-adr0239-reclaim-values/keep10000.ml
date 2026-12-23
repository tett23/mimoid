let rec fill a i = if i = 10000 then () else (a.(i) <- i; fill a (i + 1))
let rec sum a i s = if i = 10000 then s else sum a (i + 1) (s + a.(i))
let rec go a n s = if n = 0 then s else (fill a 0; go a (n - 1) (s + sum a 0 0))
let () = if go (Array.make 10000 0) 600 0 <> 29997000000 then failwith "bad"
