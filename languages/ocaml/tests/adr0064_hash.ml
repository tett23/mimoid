type c = A | B | C of int | D of string * int | E | F of { mutable x : int; y : string } | G of (int * int)
type r = { b : int; mutable a : string }
type fl = { u : float; v : float }
type pf = { p : 'a. 'a -> 'a; q : int }
type 'a w = { w1 : 'a; w2 : 'a }
type ub = U of string [@@unboxed]
type t = L | N of t * int * t
let h x = Printf.printf "%d " (Hashtbl.hash x)
let () =
  h 0; h 1; h (-1); h max_int; h min_int; h 'a'; h true; h (); h None; h (Some 3); h [];  print_newline ();
  h [1;2;3]; h ""; h "a"; h "ab"; h "abc"; h "abcd"; h "abcde"; h "\255\254\253\252\251"; h (Bytes.of_string "hello"); print_newline ();
  h 0.; h (-0.); h nan; h 1.5; h infinity; h (-3.25e10); h [|1;2|]; h [||]; h [|1.;2.|]; h (1,2); h (1,2.5,"x"); h (1,2,3,4,5,6); print_newline ();
  h A; h B; h (C 5); h (D ("q", 7)); h E; h (F {x=1;y="z"}); h (G (1,2)); h {b=1;a="s"}; h {u=1.;v=2.}; h {w1=1;w2=2}; h {w1=1.;w2=2.}; h (U "s"); print_newline ();
  h (N (N (L,1,L),2,L)); h (ref 5); h (lazy 3); h (List.init 300 (fun i -> i)); h (List.init 30 string_of_int); print_newline ();
  h (Array.init 300 float_of_int); h (Hashtbl.hash_param 3 5 [[1];[2;3];[4]]); h (Hashtbl.seeded_hash 42 "abc"); h (Hashtbl.seeded_hash (-5) 1); print_newline ();
  h (Hashtbl.hash_param 0 5 1); h (Hashtbl.hash_param 10 (-1) [1;2;3]);h (Hashtbl.hash_param 10 1000 [1;2;3]); h (Hashtbl.hash_param 10 0 [1;2]);
  Printf.printf "%d %d %d %d %d" (String.hash "xyz") (Int64.hash (-5L)) (Int64.hash 0x7fffffffffffffffL) (Int32.hash (-7l)) (Nativeint.hash (-9n));
  Printf.printf " %d %d %d %d\n" (Int.hash 7) (Float.hash 2.5) (Char.hash 'x') (Bool.hash true)
