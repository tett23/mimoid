let dyn x = Sys.opaque_identity x
let t name f = match f () with x -> Printf.printf "%s %d\n" name x | exception Division_by_zero -> Printf.printf "%s div\n" name | exception Invalid_argument m -> Printf.printf "%s %s\n" name m
let () =
  let m = dyn max_int and l = dyn min_int and one = dyn 1 and z = dyn 0 in
  Printf.printf "%d %d %d %d\n" (m + one) (l - one) (m * 2) (m * m);
  Printf.printf "%d %d %d %d\n" (- l) (abs l) (succ m) (pred l);
  Printf.printf "%d %d %d %d\n" (one lsl 62) (one lsl 61) (l lsr 0) (-1 lsr 1);
  Printf.printf "%d %d %d %d\n" ((-1) lsr 0) ((-1) lsr 62) (l asr 61) (lnot m);
  Printf.printf "%d %d\n" (l / dyn (-1)) (l mod dyn (-1));
  Printf.printf "%d %d %d %d\n" (-7 / 2) (-7 mod 2) (7 / -2) (7 mod -2);
  t "a" (fun () -> 7 / z); t "b" (fun () -> 7 mod z); t "c" (fun () -> ignore (7 / z); 1);
  t "d" (fun () -> let f = ( / ) in f 7 z); t "e" (fun () -> Int64.to_int (Int64.div 7L (Int64.of_int z)));
  t "f" (fun () -> Int32.to_int (Int32.rem 7l (Int32.of_int z)));
  let r = ref m in incr r; Printf.printf "%d " !r; decr r; Printf.printf "%d\n" !r;
  Printf.printf "%d %d\n" (List.fold_left ( + ) m [1; 2]) (List.fold_left ( * ) m [4; 5]);
  Printf.printf "%d %d %d\n" (Int64.to_int 0x7fff_ffff_ffff_ffffL) (Int64.to_int 0x4000_0000_0000_0000L) (Nativeint.to_int 0x4000_0000_0000_0000n);
  Printf.printf "%s %s\n" (Int64.to_string (Int64.add Int64.max_int 1L)) (Int64.to_string (Int64.div Int64.min_int (Int64.of_int (dyn (-1)))));
  Printf.printf "%s %s\n" (Int32.to_string (Int32.add Int32.max_int 1l)) (Int32.to_string (Int32.div Int32.min_int (Int32.of_int (dyn (-1)))));
  Printf.printf "%d %d %d\n" (int_of_float 4611686018427387904.0) (int_of_float (-4611686018427387904.0)) (int_of_float 6e18);
  Printf.printf "%d %d %d %d\n" Sys.int_size Sys.word_size Int.max_int Int.min_int;
  Printf.printf "%x %u %o %X %i|%lx %lu|%Lx %Lu|%nx %nu|%#x %#u %d\n" (-1) (-1) (-2) l m (-1l) (-1l) (-1L) (-1L) (-1n) (-1n) (-1) (-1) l;
  Printf.printf "%d %d %d\n" 0x7fffffffffffffff (-4611686018427387904) 0x4000000000000000;
  Printf.printf "%d\n" (match l with -4611686018427387904 -> 1 | _ -> 2);
  Printf.printf "%d\n" (match dyn (-1) with 0x7fffffffffffffff -> 1 | _ -> 2);
  Printf.printf "%s\n" (string_of_int l);
  Printf.printf "%b %b\n" (m + one < m) (l - one > l);
  let n = ref 0 in for i = m - 2 to m do n := !n + (i - m) done; Printf.printf "%d\n" !n;
  let n = ref 0 in for i = l + 2 downto l do n := !n + (i - l) done; Printf.printf "%d\n" !n;
  let a = [|1; 2|] in
  t "g" (fun () -> a.(dyn 2)); t "h" (fun () -> a.(dyn (-1))); t "i" (fun () -> a.(dyn 2) <- 9; 1); t "j" (fun () -> [||].(z));
  t "k" (fun () -> Char.code "abc".[dyn 5]); t "l" (fun () -> Array.get a (dyn 5)); t "m" (fun () -> Array.set a (dyn (-1)) 3; 1);
  t "n" (fun () -> Char.code (String.get "abc" (dyn 3))); t "o" (fun () -> Char.code (Bytes.get (Bytes.of_string "abc") (dyn 3)));
  t "p" (fun () -> Bytes.set (Bytes.of_string "abc") (dyn 3) 'x'; 1); t "q" (fun () -> Char.code (Bytes.get (Bytes.of_string "abc") (dyn (-1))));
  t "r" (fun () -> Char.code (Char.chr (dyn 256)));
  t "s" (fun () -> Array.unsafe_get a 1);
  Printf.printf "%d %d\n" a.(0) a.(1);
  Printf.printf "%d %d\n" (Int.shift_right_logical (-1) 1) (Int.neg l);
  let c = Atomic.make m in ignore (Atomic.fetch_and_add c 1); Printf.printf "%d\n" (Atomic.get c);
  Printf.printf "%d %d\n" (truncate 6e18) (Float.to_int (-6e18))
