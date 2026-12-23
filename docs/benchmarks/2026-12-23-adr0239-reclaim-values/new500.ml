let rec fill a i = if i = 500 then () else (a.(i) <- i; fill a (i + 1))
let rec sum a i s = if i = 500 then s else sum a (i + 1) (s + a.(i))
let rec go n s = if n = 0 then s else (let a = Array.make 500 0 in fill a 0; go (n - 1) (s + sum a 0 0))
let () = if go 12000 0 <> 1497000000 then failwith "bad"
