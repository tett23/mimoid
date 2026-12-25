let size = 5_000_000
let () =
  let composite = Array.make (size + 1) false and count = ref 0 in
  for i = 2 to size do
    if not composite.(i) then begin
      incr count;
      let j = ref (i + i) in
      while !j <= size do composite.(!j) <- true; j := !j + i done
    end
  done;
  print_int !count
