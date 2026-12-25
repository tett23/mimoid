let f0 ~a z ~b ~c = string_of_int a ^ string_of_int z ^ string_of_int b ^ string_of_int c
let () = print_endline (String.concat " " [
  f0 1 2 3 4;
  f0 ~a:1 2 ~b:3 ~c:4;
  f0 ~a:1 2 ~c:3 ~b:4;
  f0 ~a:1 ~b:2 3 ~c:4;
  f0 ~a:1 ~b:2 ~c:3 4;
  f0 ~a:1 ~c:2 3 ~b:4;
  f0 ~a:1 ~c:2 ~b:3 4;
  f0 1 ~a:2 ~b:3 ~c:4;
])
let () = print_endline (String.concat " " [
  f0 1 ~a:2 ~c:3 ~b:4;
  f0 1 ~b:2 ~a:3 ~c:4;
  f0 1 ~b:2 ~c:3 ~a:4;
  f0 1 ~c:2 ~a:3 ~b:4;
  f0 1 ~c:2 ~b:3 ~a:4;
  f0 ~b:1 ~a:2 3 ~c:4;
  f0 ~b:1 ~a:2 ~c:3 4;
  f0 ~b:1 2 ~a:3 ~c:4;
])
let () = print_endline (String.concat " " [
  f0 ~b:1 2 ~c:3 ~a:4;
  f0 ~b:1 ~c:2 ~a:3 4;
  f0 ~b:1 ~c:2 3 ~a:4;
  f0 ~c:1 ~a:2 3 ~b:4;
  f0 ~c:1 ~a:2 ~b:3 4;
  f0 ~c:1 2 ~a:3 ~b:4;
  f0 ~c:1 2 ~b:3 ~a:4;
  f0 ~c:1 ~b:2 ~a:3 4;
])
let () = print_endline (String.concat " " [
  f0 ~c:1 ~b:2 3 ~a:4;
])
let f1 ~a ?(x = 8) ~b z ~c = string_of_int a ^ string_of_int x ^ string_of_int b ^ string_of_int z ^ string_of_int c
let () = print_endline (String.concat " " [
  f1 1 2 3 4;
  f1 ~a:1 ~b:2 3 ~c:4;
  f1 ~a:1 ~b:2 ~c:3 4;
  f1 ~a:1 2 ~b:3 ~c:4;
  f1 ~a:1 2 ~c:3 ~b:4;
  f1 ~a:1 ~c:2 ~b:3 4;
  f1 ~a:1 ~c:2 3 ~b:4;
  f1 ~b:1 ~a:2 3 ~c:4;
])
let () = print_endline (String.concat " " [
  f1 ~b:1 ~a:2 ~c:3 4;
  f1 ~b:1 2 ~a:3 ~c:4;
  f1 ~b:1 2 ~c:3 ~a:4;
  f1 ~b:1 ~c:2 ~a:3 4;
  f1 ~b:1 ~c:2 3 ~a:4;
  f1 1 ~a:2 ~b:3 ~c:4;
  f1 1 ~a:2 ~c:3 ~b:4;
  f1 1 ~b:2 ~a:3 ~c:4;
])
let () = print_endline (String.concat " " [
  f1 1 ~b:2 ~c:3 ~a:4;
  f1 1 ~c:2 ~a:3 ~b:4;
  f1 1 ~c:2 ~b:3 ~a:4;
  f1 ~c:1 ~a:2 ~b:3 4;
  f1 ~c:1 ~a:2 3 ~b:4;
  f1 ~c:1 ~b:2 ~a:3 4;
  f1 ~c:1 ~b:2 3 ~a:4;
  f1 ~c:1 2 ~a:3 ~b:4;
])
let () = print_endline (String.concat " " [
  f1 ~c:1 2 ~b:3 ~a:4;
  f1 ~a:1 ~b:2 3 ~c:4 ~x:5;
  f1 ~a:1 ~b:2 3 ?x:(Some 4) ~c:5;
  f1 ~a:1 ~b:2 ~c:3 4 ~x:5;
  f1 ~a:1 ~b:2 ~c:3 ?x:(Some 4) 5;
  f1 ~a:1 ~b:2 ~x:3 4 ~c:5;
  f1 ~a:1 ~b:2 ?x:(Some 3) ~c:4 5;
  f1 ~a:1 2 ~b:3 ~c:4 ~x:5;
])
let () = print_endline (String.concat " " [
  f1 ~a:1 2 ~b:3 ?x:(Some 4) ~c:5;
  f1 ~a:1 2 ~c:3 ~b:4 ~x:5;
  f1 ~a:1 2 ~c:3 ?x:(Some 4) ~b:5;
  f1 ~a:1 2 ~x:3 ~b:4 ~c:5;
  f1 ~a:1 2 ?x:(Some 3) ~c:4 ~b:5;
  f1 ~a:1 ~c:2 ~b:3 4 ~x:5;
  f1 ~a:1 ~c:2 ~b:3 ?x:(Some 4) 5;
  f1 ~a:1 ~c:2 3 ~b:4 ~x:5;
])
let () = print_endline (String.concat " " [
  f1 ~a:1 ~c:2 3 ?x:(Some 4) ~b:5;
  f1 ~a:1 ~c:2 ~x:3 ~b:4 5;
  f1 ~a:1 ~c:2 ?x:(Some 3) 4 ~b:5;
  f1 ~a:1 ~x:2 ~b:3 4 ~c:5;
  f1 ~a:1 ?x:(Some 2) ~b:3 ~c:4 5;
  f1 ~a:1 ~x:2 3 ~b:4 ~c:5;
  f1 ~a:1 ?x:(Some 2) 3 ~c:4 ~b:5;
  f1 ~a:1 ~x:2 ~c:3 ~b:4 5;
])
let () = print_endline (String.concat " " [
  f1 ~a:1 ?x:(Some 2) ~c:3 4 ~b:5;
  f1 ~b:1 ~a:2 3 ~c:4 ~x:5;
  f1 ~b:1 ~a:2 3 ?x:(Some 4) ~c:5;
  f1 ~b:1 ~a:2 ~c:3 4 ~x:5;
  f1 ~b:1 ~a:2 ~c:3 ?x:(Some 4) 5;
  f1 ~b:1 ~a:2 ~x:3 4 ~c:5;
  f1 ~b:1 ~a:2 ?x:(Some 3) ~c:4 5;
  f1 ~b:1 2 ~a:3 ~c:4 ~x:5;
])
let () = print_endline (String.concat " " [
  f1 ~b:1 2 ~a:3 ?x:(Some 4) ~c:5;
  f1 ~b:1 2 ~c:3 ~a:4 ~x:5;
  f1 ~b:1 2 ~c:3 ?x:(Some 4) ~a:5;
  f1 ~b:1 2 ~x:3 ~a:4 ~c:5;
  f1 ~b:1 2 ?x:(Some 3) ~c:4 ~a:5;
  f1 ~b:1 ~c:2 ~a:3 4 ~x:5;
  f1 ~b:1 ~c:2 ~a:3 ?x:(Some 4) 5;
  f1 ~b:1 ~c:2 3 ~a:4 ~x:5;
])
let () = print_endline (String.concat " " [
  f1 ~b:1 ~c:2 3 ?x:(Some 4) ~a:5;
  f1 ~b:1 ~c:2 ~x:3 ~a:4 5;
  f1 ~b:1 ~c:2 ?x:(Some 3) 4 ~a:5;
  f1 ~b:1 ~x:2 ~a:3 4 ~c:5;
  f1 ~b:1 ?x:(Some 2) ~a:3 ~c:4 5;
  f1 ~b:1 ~x:2 3 ~a:4 ~c:5;
  f1 ~b:1 ?x:(Some 2) 3 ~c:4 ~a:5;
  f1 ~b:1 ~x:2 ~c:3 ~a:4 5;
])
let () = print_endline (String.concat " " [
  f1 ~b:1 ?x:(Some 2) ~c:3 4 ~a:5;
  f1 1 ~a:2 ~b:3 ~c:4 ~x:5;
  f1 1 ~a:2 ~b:3 ?x:(Some 4) ~c:5;
  f1 1 ~a:2 ~c:3 ~b:4 ~x:5;
  f1 1 ~a:2 ~c:3 ?x:(Some 4) ~b:5;
  f1 1 ~a:2 ~x:3 ~b:4 ~c:5;
  f1 1 ~a:2 ?x:(Some 3) ~c:4 ~b:5;
  f1 1 ~b:2 ~a:3 ~c:4 ~x:5;
])
let () = print_endline (String.concat " " [
  f1 1 ~b:2 ~a:3 ?x:(Some 4) ~c:5;
  f1 1 ~b:2 ~c:3 ~a:4 ~x:5;
  f1 1 ~b:2 ~c:3 ?x:(Some 4) ~a:5;
  f1 1 ~b:2 ~x:3 ~a:4 ~c:5;
  f1 1 ~b:2 ?x:(Some 3) ~c:4 ~a:5;
  f1 1 ~c:2 ~a:3 ~b:4 ~x:5;
  f1 1 ~c:2 ~a:3 ?x:(Some 4) ~b:5;
  f1 1 ~c:2 ~b:3 ~a:4 ~x:5;
])
let () = print_endline (String.concat " " [
  f1 1 ~c:2 ~b:3 ?x:(Some 4) ~a:5;
  f1 1 ~c:2 ~x:3 ~a:4 ~b:5;
  f1 1 ~c:2 ?x:(Some 3) ~b:4 ~a:5;
  f1 1 ~x:2 ~a:3 ~b:4 ~c:5;
  f1 1 ?x:(Some 2) ~a:3 ~c:4 ~b:5;
  f1 1 ~x:2 ~b:3 ~a:4 ~c:5;
  f1 1 ?x:(Some 2) ~b:3 ~c:4 ~a:5;
  f1 1 ~x:2 ~c:3 ~a:4 ~b:5;
])
let () = print_endline (String.concat " " [
  f1 1 ?x:(Some 2) ~c:3 ~b:4 ~a:5;
  f1 ~c:1 ~a:2 ~b:3 4 ~x:5;
  f1 ~c:1 ~a:2 ~b:3 ?x:(Some 4) 5;
  f1 ~c:1 ~a:2 3 ~b:4 ~x:5;
  f1 ~c:1 ~a:2 3 ?x:(Some 4) ~b:5;
  f1 ~c:1 ~a:2 ~x:3 ~b:4 5;
  f1 ~c:1 ~a:2 ?x:(Some 3) 4 ~b:5;
  f1 ~c:1 ~b:2 ~a:3 4 ~x:5;
])
let () = print_endline (String.concat " " [
  f1 ~c:1 ~b:2 ~a:3 ?x:(Some 4) 5;
  f1 ~c:1 ~b:2 3 ~a:4 ~x:5;
  f1 ~c:1 ~b:2 3 ?x:(Some 4) ~a:5;
  f1 ~c:1 ~b:2 ~x:3 ~a:4 5;
  f1 ~c:1 ~b:2 ?x:(Some 3) 4 ~a:5;
  f1 ~c:1 2 ~a:3 ~b:4 ~x:5;
  f1 ~c:1 2 ~a:3 ?x:(Some 4) ~b:5;
  f1 ~c:1 2 ~b:3 ~a:4 ~x:5;
])
let () = print_endline (String.concat " " [
  f1 ~c:1 2 ~b:3 ?x:(Some 4) ~a:5;
  f1 ~c:1 2 ~x:3 ~a:4 ~b:5;
  f1 ~c:1 2 ?x:(Some 3) ~b:4 ~a:5;
  f1 ~c:1 ~x:2 ~a:3 ~b:4 5;
  f1 ~c:1 ?x:(Some 2) ~a:3 4 ~b:5;
  f1 ~c:1 ~x:2 ~b:3 ~a:4 5;
  f1 ~c:1 ?x:(Some 2) ~b:3 4 ~a:5;
  f1 ~c:1 ~x:2 3 ~a:4 ~b:5;
])
let () = print_endline (String.concat " " [
  f1 ~c:1 ?x:(Some 2) 3 ~b:4 ~a:5;
  f1 ~x:1 ~a:2 ~b:3 4 ~c:5;
  f1 ?x:(Some 1) ~a:2 ~b:3 ~c:4 5;
  f1 ~x:1 ~a:2 3 ~b:4 ~c:5;
  f1 ?x:(Some 1) ~a:2 3 ~c:4 ~b:5;
  f1 ~x:1 ~a:2 ~c:3 ~b:4 5;
  f1 ?x:(Some 1) ~a:2 ~c:3 4 ~b:5;
  f1 ~x:1 ~b:2 ~a:3 4 ~c:5;
])
let () = print_endline (String.concat " " [
  f1 ?x:(Some 1) ~b:2 ~a:3 ~c:4 5;
  f1 ~x:1 ~b:2 3 ~a:4 ~c:5;
  f1 ?x:(Some 1) ~b:2 3 ~c:4 ~a:5;
  f1 ~x:1 ~b:2 ~c:3 ~a:4 5;
  f1 ?x:(Some 1) ~b:2 ~c:3 4 ~a:5;
  f1 ~x:1 2 ~a:3 ~b:4 ~c:5;
  f1 ?x:(Some 1) 2 ~a:3 ~c:4 ~b:5;
  f1 ~x:1 2 ~b:3 ~a:4 ~c:5;
])
let () = print_endline (String.concat " " [
  f1 ?x:(Some 1) 2 ~b:3 ~c:4 ~a:5;
  f1 ~x:1 2 ~c:3 ~a:4 ~b:5;
  f1 ?x:(Some 1) 2 ~c:3 ~b:4 ~a:5;
  f1 ~x:1 ~c:2 ~a:3 ~b:4 5;
  f1 ?x:(Some 1) ~c:2 ~a:3 4 ~b:5;
  f1 ~x:1 ~c:2 ~b:3 ~a:4 5;
  f1 ?x:(Some 1) ~c:2 ~b:3 4 ~a:5;
  f1 ~x:1 ~c:2 3 ~a:4 ~b:5;
])
let () = print_endline (String.concat " " [
  f1 ?x:(Some 1) ~c:2 3 ~b:4 ~a:5;
])
let f2 ?(x = 8) ~a ~b ?(y = 8) z ~c = string_of_int x ^ string_of_int a ^ string_of_int b ^ string_of_int y ^ string_of_int z ^ string_of_int c
let () = print_endline (String.concat " " [
  f2 1 2 3 4;
  f2 ~a:1 ~b:2 3 ~c:4;
  f2 ~a:1 ~b:2 ~c:3 4;
  f2 ~a:1 2 ~b:3 ~c:4;
  f2 ~a:1 2 ~c:3 ~b:4;
  f2 ~a:1 ~c:2 ~b:3 4;
  f2 ~a:1 ~c:2 3 ~b:4;
  f2 ~b:1 ~a:2 3 ~c:4;
])
let () = print_endline (String.concat " " [
  f2 ~b:1 ~a:2 ~c:3 4;
  f2 ~b:1 2 ~a:3 ~c:4;
  f2 ~b:1 2 ~c:3 ~a:4;
  f2 ~b:1 ~c:2 ~a:3 4;
  f2 ~b:1 ~c:2 3 ~a:4;
  f2 1 ~a:2 ~b:3 ~c:4;
  f2 1 ~a:2 ~c:3 ~b:4;
  f2 1 ~b:2 ~a:3 ~c:4;
])
let () = print_endline (String.concat " " [
  f2 1 ~b:2 ~c:3 ~a:4;
  f2 1 ~c:2 ~a:3 ~b:4;
  f2 1 ~c:2 ~b:3 ~a:4;
  f2 ~c:1 ~a:2 ~b:3 4;
  f2 ~c:1 ~a:2 3 ~b:4;
  f2 ~c:1 ~b:2 ~a:3 4;
  f2 ~c:1 ~b:2 3 ~a:4;
  f2 ~c:1 2 ~a:3 ~b:4;
])
let () = print_endline (String.concat " " [
  f2 ~c:1 2 ~b:3 ~a:4;
  f2 ~a:1 ~b:2 3 ~c:4 ~x:5;
  f2 ~a:1 ~b:2 3 ?x:(Some 4) ~c:5;
  f2 ~a:1 ~b:2 ~c:3 4 ~x:5;
  f2 ~a:1 ~b:2 ~c:3 ?x:(Some 4) 5;
  f2 ~a:1 ~b:2 ~x:3 4 ~c:5;
  f2 ~a:1 ~b:2 ?x:(Some 3) ~c:4 5;
  f2 ~a:1 2 ~b:3 ~c:4 ~x:5;
])
let () = print_endline (String.concat " " [
  f2 ~a:1 2 ~b:3 ?x:(Some 4) ~c:5;
  f2 ~a:1 2 ~c:3 ~b:4 ~x:5;
  f2 ~a:1 2 ~c:3 ?x:(Some 4) ~b:5;
  f2 ~a:1 2 ~x:3 ~b:4 ~c:5;
  f2 ~a:1 2 ?x:(Some 3) ~c:4 ~b:5;
  f2 ~a:1 ~c:2 ~b:3 4 ~x:5;
  f2 ~a:1 ~c:2 ~b:3 ?x:(Some 4) 5;
  f2 ~a:1 ~c:2 3 ~b:4 ~x:5;
])
let () = print_endline (String.concat " " [
  f2 ~a:1 ~c:2 3 ?x:(Some 4) ~b:5;
  f2 ~a:1 ~c:2 ~x:3 ~b:4 5;
  f2 ~a:1 ~c:2 ?x:(Some 3) 4 ~b:5;
  f2 ~a:1 ~x:2 ~b:3 4 ~c:5;
  f2 ~a:1 ?x:(Some 2) ~b:3 ~c:4 5;
  f2 ~a:1 ~x:2 3 ~b:4 ~c:5;
  f2 ~a:1 ?x:(Some 2) 3 ~c:4 ~b:5;
  f2 ~a:1 ~x:2 ~c:3 ~b:4 5;
])
let () = print_endline (String.concat " " [
  f2 ~a:1 ?x:(Some 2) ~c:3 4 ~b:5;
  f2 ~b:1 ~a:2 3 ~c:4 ~x:5;
  f2 ~b:1 ~a:2 3 ?x:(Some 4) ~c:5;
  f2 ~b:1 ~a:2 ~c:3 4 ~x:5;
  f2 ~b:1 ~a:2 ~c:3 ?x:(Some 4) 5;
  f2 ~b:1 ~a:2 ~x:3 4 ~c:5;
  f2 ~b:1 ~a:2 ?x:(Some 3) ~c:4 5;
  f2 ~b:1 2 ~a:3 ~c:4 ~x:5;
])
let () = print_endline (String.concat " " [
  f2 ~b:1 2 ~a:3 ?x:(Some 4) ~c:5;
  f2 ~b:1 2 ~c:3 ~a:4 ~x:5;
  f2 ~b:1 2 ~c:3 ?x:(Some 4) ~a:5;
  f2 ~b:1 2 ~x:3 ~a:4 ~c:5;
  f2 ~b:1 2 ?x:(Some 3) ~c:4 ~a:5;
  f2 ~b:1 ~c:2 ~a:3 4 ~x:5;
  f2 ~b:1 ~c:2 ~a:3 ?x:(Some 4) 5;
  f2 ~b:1 ~c:2 3 ~a:4 ~x:5;
])
let () = print_endline (String.concat " " [
  f2 ~b:1 ~c:2 3 ?x:(Some 4) ~a:5;
  f2 ~b:1 ~c:2 ~x:3 ~a:4 5;
  f2 ~b:1 ~c:2 ?x:(Some 3) 4 ~a:5;
  f2 ~b:1 ~x:2 ~a:3 4 ~c:5;
  f2 ~b:1 ?x:(Some 2) ~a:3 ~c:4 5;
  f2 ~b:1 ~x:2 3 ~a:4 ~c:5;
  f2 ~b:1 ?x:(Some 2) 3 ~c:4 ~a:5;
  f2 ~b:1 ~x:2 ~c:3 ~a:4 5;
])
let () = print_endline (String.concat " " [
  f2 ~b:1 ?x:(Some 2) ~c:3 4 ~a:5;
  f2 1 ~a:2 ~b:3 ~c:4 ~x:5;
  f2 1 ~a:2 ~b:3 ?x:(Some 4) ~c:5;
  f2 1 ~a:2 ~c:3 ~b:4 ~x:5;
  f2 1 ~a:2 ~c:3 ?x:(Some 4) ~b:5;
  f2 1 ~a:2 ~x:3 ~b:4 ~c:5;
  f2 1 ~a:2 ?x:(Some 3) ~c:4 ~b:5;
  f2 1 ~b:2 ~a:3 ~c:4 ~x:5;
])
let () = print_endline (String.concat " " [
  f2 1 ~b:2 ~a:3 ?x:(Some 4) ~c:5;
  f2 1 ~b:2 ~c:3 ~a:4 ~x:5;
  f2 1 ~b:2 ~c:3 ?x:(Some 4) ~a:5;
  f2 1 ~b:2 ~x:3 ~a:4 ~c:5;
  f2 1 ~b:2 ?x:(Some 3) ~c:4 ~a:5;
  f2 1 ~c:2 ~a:3 ~b:4 ~x:5;
  f2 1 ~c:2 ~a:3 ?x:(Some 4) ~b:5;
  f2 1 ~c:2 ~b:3 ~a:4 ~x:5;
])
let () = print_endline (String.concat " " [
  f2 1 ~c:2 ~b:3 ?x:(Some 4) ~a:5;
  f2 1 ~c:2 ~x:3 ~a:4 ~b:5;
  f2 1 ~c:2 ?x:(Some 3) ~b:4 ~a:5;
  f2 1 ~x:2 ~a:3 ~b:4 ~c:5;
  f2 1 ?x:(Some 2) ~a:3 ~c:4 ~b:5;
  f2 1 ~x:2 ~b:3 ~a:4 ~c:5;
  f2 1 ?x:(Some 2) ~b:3 ~c:4 ~a:5;
  f2 1 ~x:2 ~c:3 ~a:4 ~b:5;
])
let () = print_endline (String.concat " " [
  f2 1 ?x:(Some 2) ~c:3 ~b:4 ~a:5;
  f2 ~c:1 ~a:2 ~b:3 4 ~x:5;
  f2 ~c:1 ~a:2 ~b:3 ?x:(Some 4) 5;
  f2 ~c:1 ~a:2 3 ~b:4 ~x:5;
  f2 ~c:1 ~a:2 3 ?x:(Some 4) ~b:5;
  f2 ~c:1 ~a:2 ~x:3 ~b:4 5;
  f2 ~c:1 ~a:2 ?x:(Some 3) 4 ~b:5;
  f2 ~c:1 ~b:2 ~a:3 4 ~x:5;
])
let () = print_endline (String.concat " " [
  f2 ~c:1 ~b:2 ~a:3 ?x:(Some 4) 5;
  f2 ~c:1 ~b:2 3 ~a:4 ~x:5;
  f2 ~c:1 ~b:2 3 ?x:(Some 4) ~a:5;
  f2 ~c:1 ~b:2 ~x:3 ~a:4 5;
  f2 ~c:1 ~b:2 ?x:(Some 3) 4 ~a:5;
  f2 ~c:1 2 ~a:3 ~b:4 ~x:5;
  f2 ~c:1 2 ~a:3 ?x:(Some 4) ~b:5;
  f2 ~c:1 2 ~b:3 ~a:4 ~x:5;
])
let () = print_endline (String.concat " " [
  f2 ~c:1 2 ~b:3 ?x:(Some 4) ~a:5;
  f2 ~c:1 2 ~x:3 ~a:4 ~b:5;
  f2 ~c:1 2 ?x:(Some 3) ~b:4 ~a:5;
  f2 ~c:1 ~x:2 ~a:3 ~b:4 5;
  f2 ~c:1 ?x:(Some 2) ~a:3 4 ~b:5;
  f2 ~c:1 ~x:2 ~b:3 ~a:4 5;
  f2 ~c:1 ?x:(Some 2) ~b:3 4 ~a:5;
  f2 ~c:1 ~x:2 3 ~a:4 ~b:5;
])
let () = print_endline (String.concat " " [
  f2 ~c:1 ?x:(Some 2) 3 ~b:4 ~a:5;
  f2 ~x:1 ~a:2 ~b:3 4 ~c:5;
  f2 ?x:(Some 1) ~a:2 ~b:3 ~c:4 5;
  f2 ~x:1 ~a:2 3 ~b:4 ~c:5;
  f2 ?x:(Some 1) ~a:2 3 ~c:4 ~b:5;
  f2 ~x:1 ~a:2 ~c:3 ~b:4 5;
  f2 ?x:(Some 1) ~a:2 ~c:3 4 ~b:5;
  f2 ~x:1 ~b:2 ~a:3 4 ~c:5;
])
let () = print_endline (String.concat " " [
  f2 ?x:(Some 1) ~b:2 ~a:3 ~c:4 5;
  f2 ~x:1 ~b:2 3 ~a:4 ~c:5;
  f2 ?x:(Some 1) ~b:2 3 ~c:4 ~a:5;
  f2 ~x:1 ~b:2 ~c:3 ~a:4 5;
  f2 ?x:(Some 1) ~b:2 ~c:3 4 ~a:5;
  f2 ~x:1 2 ~a:3 ~b:4 ~c:5;
  f2 ?x:(Some 1) 2 ~a:3 ~c:4 ~b:5;
  f2 ~x:1 2 ~b:3 ~a:4 ~c:5;
])
let () = print_endline (String.concat " " [
  f2 ?x:(Some 1) 2 ~b:3 ~c:4 ~a:5;
  f2 ~x:1 2 ~c:3 ~a:4 ~b:5;
  f2 ?x:(Some 1) 2 ~c:3 ~b:4 ~a:5;
  f2 ~x:1 ~c:2 ~a:3 ~b:4 5;
  f2 ?x:(Some 1) ~c:2 ~a:3 4 ~b:5;
  f2 ~x:1 ~c:2 ~b:3 ~a:4 5;
  f2 ?x:(Some 1) ~c:2 ~b:3 4 ~a:5;
  f2 ~x:1 ~c:2 3 ~a:4 ~b:5;
])
let () = print_endline (String.concat " " [
  f2 ?x:(Some 1) ~c:2 3 ~b:4 ~a:5;
  f2 ~a:1 ~b:2 3 ~c:4 ~y:5;
  f2 ~a:1 ~b:2 3 ?y:(Some 4) ~c:5;
  f2 ~a:1 ~b:2 ~c:3 4 ~y:5;
  f2 ~a:1 ~b:2 ~c:3 ?y:(Some 4) 5;
  f2 ~a:1 ~b:2 ~y:3 4 ~c:5;
  f2 ~a:1 ~b:2 ?y:(Some 3) ~c:4 5;
  f2 ~a:1 2 ~b:3 ~c:4 ~y:5;
])
let () = print_endline (String.concat " " [
  f2 ~a:1 2 ~b:3 ?y:(Some 4) ~c:5;
  f2 ~a:1 2 ~c:3 ~b:4 ~y:5;
  f2 ~a:1 2 ~c:3 ?y:(Some 4) ~b:5;
  f2 ~a:1 2 ~y:3 ~b:4 ~c:5;
  f2 ~a:1 2 ?y:(Some 3) ~c:4 ~b:5;
  f2 ~a:1 ~c:2 ~b:3 4 ~y:5;
  f2 ~a:1 ~c:2 ~b:3 ?y:(Some 4) 5;
  f2 ~a:1 ~c:2 3 ~b:4 ~y:5;
])
let () = print_endline (String.concat " " [
  f2 ~a:1 ~c:2 3 ?y:(Some 4) ~b:5;
  f2 ~a:1 ~c:2 ~y:3 ~b:4 5;
  f2 ~a:1 ~c:2 ?y:(Some 3) 4 ~b:5;
  f2 ~a:1 ~y:2 ~b:3 4 ~c:5;
  f2 ~a:1 ?y:(Some 2) ~b:3 ~c:4 5;
  f2 ~a:1 ~y:2 3 ~b:4 ~c:5;
  f2 ~a:1 ?y:(Some 2) 3 ~c:4 ~b:5;
  f2 ~a:1 ~y:2 ~c:3 ~b:4 5;
])
let () = print_endline (String.concat " " [
  f2 ~a:1 ?y:(Some 2) ~c:3 4 ~b:5;
  f2 ~b:1 ~a:2 3 ~c:4 ~y:5;
  f2 ~b:1 ~a:2 3 ?y:(Some 4) ~c:5;
  f2 ~b:1 ~a:2 ~c:3 4 ~y:5;
  f2 ~b:1 ~a:2 ~c:3 ?y:(Some 4) 5;
  f2 ~b:1 ~a:2 ~y:3 4 ~c:5;
  f2 ~b:1 ~a:2 ?y:(Some 3) ~c:4 5;
  f2 ~b:1 2 ~a:3 ~c:4 ~y:5;
])
let () = print_endline (String.concat " " [
  f2 ~b:1 2 ~a:3 ?y:(Some 4) ~c:5;
  f2 ~b:1 2 ~c:3 ~a:4 ~y:5;
  f2 ~b:1 2 ~c:3 ?y:(Some 4) ~a:5;
  f2 ~b:1 2 ~y:3 ~a:4 ~c:5;
  f2 ~b:1 2 ?y:(Some 3) ~c:4 ~a:5;
  f2 ~b:1 ~c:2 ~a:3 4 ~y:5;
  f2 ~b:1 ~c:2 ~a:3 ?y:(Some 4) 5;
  f2 ~b:1 ~c:2 3 ~a:4 ~y:5;
])
let () = print_endline (String.concat " " [
  f2 ~b:1 ~c:2 3 ?y:(Some 4) ~a:5;
  f2 ~b:1 ~c:2 ~y:3 ~a:4 5;
  f2 ~b:1 ~c:2 ?y:(Some 3) 4 ~a:5;
  f2 ~b:1 ~y:2 ~a:3 4 ~c:5;
  f2 ~b:1 ?y:(Some 2) ~a:3 ~c:4 5;
  f2 ~b:1 ~y:2 3 ~a:4 ~c:5;
  f2 ~b:1 ?y:(Some 2) 3 ~c:4 ~a:5;
  f2 ~b:1 ~y:2 ~c:3 ~a:4 5;
])
let () = print_endline (String.concat " " [
  f2 ~b:1 ?y:(Some 2) ~c:3 4 ~a:5;
  f2 1 ~a:2 ~b:3 ~c:4 ~y:5;
  f2 1 ~a:2 ~b:3 ?y:(Some 4) ~c:5;
  f2 1 ~a:2 ~c:3 ~b:4 ~y:5;
  f2 1 ~a:2 ~c:3 ?y:(Some 4) ~b:5;
  f2 1 ~a:2 ~y:3 ~b:4 ~c:5;
  f2 1 ~a:2 ?y:(Some 3) ~c:4 ~b:5;
  f2 1 ~b:2 ~a:3 ~c:4 ~y:5;
])
let () = print_endline (String.concat " " [
  f2 1 ~b:2 ~a:3 ?y:(Some 4) ~c:5;
  f2 1 ~b:2 ~c:3 ~a:4 ~y:5;
  f2 1 ~b:2 ~c:3 ?y:(Some 4) ~a:5;
  f2 1 ~b:2 ~y:3 ~a:4 ~c:5;
  f2 1 ~b:2 ?y:(Some 3) ~c:4 ~a:5;
  f2 1 ~c:2 ~a:3 ~b:4 ~y:5;
  f2 1 ~c:2 ~a:3 ?y:(Some 4) ~b:5;
  f2 1 ~c:2 ~b:3 ~a:4 ~y:5;
])
let () = print_endline (String.concat " " [
  f2 1 ~c:2 ~b:3 ?y:(Some 4) ~a:5;
  f2 1 ~c:2 ~y:3 ~a:4 ~b:5;
  f2 1 ~c:2 ?y:(Some 3) ~b:4 ~a:5;
  f2 1 ~y:2 ~a:3 ~b:4 ~c:5;
  f2 1 ?y:(Some 2) ~a:3 ~c:4 ~b:5;
  f2 1 ~y:2 ~b:3 ~a:4 ~c:5;
  f2 1 ?y:(Some 2) ~b:3 ~c:4 ~a:5;
  f2 1 ~y:2 ~c:3 ~a:4 ~b:5;
])
let () = print_endline (String.concat " " [
  f2 1 ?y:(Some 2) ~c:3 ~b:4 ~a:5;
  f2 ~c:1 ~a:2 ~b:3 4 ~y:5;
  f2 ~c:1 ~a:2 ~b:3 ?y:(Some 4) 5;
  f2 ~c:1 ~a:2 3 ~b:4 ~y:5;
  f2 ~c:1 ~a:2 3 ?y:(Some 4) ~b:5;
  f2 ~c:1 ~a:2 ~y:3 ~b:4 5;
  f2 ~c:1 ~a:2 ?y:(Some 3) 4 ~b:5;
  f2 ~c:1 ~b:2 ~a:3 4 ~y:5;
])
let () = print_endline (String.concat " " [
  f2 ~c:1 ~b:2 ~a:3 ?y:(Some 4) 5;
  f2 ~c:1 ~b:2 3 ~a:4 ~y:5;
  f2 ~c:1 ~b:2 3 ?y:(Some 4) ~a:5;
  f2 ~c:1 ~b:2 ~y:3 ~a:4 5;
  f2 ~c:1 ~b:2 ?y:(Some 3) 4 ~a:5;
  f2 ~c:1 2 ~a:3 ~b:4 ~y:5;
  f2 ~c:1 2 ~a:3 ?y:(Some 4) ~b:5;
  f2 ~c:1 2 ~b:3 ~a:4 ~y:5;
])
let () = print_endline (String.concat " " [
  f2 ~c:1 2 ~b:3 ?y:(Some 4) ~a:5;
  f2 ~c:1 2 ~y:3 ~a:4 ~b:5;
  f2 ~c:1 2 ?y:(Some 3) ~b:4 ~a:5;
  f2 ~c:1 ~y:2 ~a:3 ~b:4 5;
  f2 ~c:1 ?y:(Some 2) ~a:3 4 ~b:5;
  f2 ~c:1 ~y:2 ~b:3 ~a:4 5;
  f2 ~c:1 ?y:(Some 2) ~b:3 4 ~a:5;
  f2 ~c:1 ~y:2 3 ~a:4 ~b:5;
])
let () = print_endline (String.concat " " [
  f2 ~c:1 ?y:(Some 2) 3 ~b:4 ~a:5;
  f2 ~y:1 ~a:2 ~b:3 4 ~c:5;
  f2 ?y:(Some 1) ~a:2 ~b:3 ~c:4 5;
  f2 ~y:1 ~a:2 3 ~b:4 ~c:5;
  f2 ?y:(Some 1) ~a:2 3 ~c:4 ~b:5;
  f2 ~y:1 ~a:2 ~c:3 ~b:4 5;
  f2 ?y:(Some 1) ~a:2 ~c:3 4 ~b:5;
  f2 ~y:1 ~b:2 ~a:3 4 ~c:5;
])
let () = print_endline (String.concat " " [
  f2 ?y:(Some 1) ~b:2 ~a:3 ~c:4 5;
  f2 ~y:1 ~b:2 3 ~a:4 ~c:5;
  f2 ?y:(Some 1) ~b:2 3 ~c:4 ~a:5;
  f2 ~y:1 ~b:2 ~c:3 ~a:4 5;
  f2 ?y:(Some 1) ~b:2 ~c:3 4 ~a:5;
  f2 ~y:1 2 ~a:3 ~b:4 ~c:5;
  f2 ?y:(Some 1) 2 ~a:3 ~c:4 ~b:5;
  f2 ~y:1 2 ~b:3 ~a:4 ~c:5;
])
let () = print_endline (String.concat " " [
  f2 ?y:(Some 1) 2 ~b:3 ~c:4 ~a:5;
  f2 ~y:1 2 ~c:3 ~a:4 ~b:5;
  f2 ?y:(Some 1) 2 ~c:3 ~b:4 ~a:5;
  f2 ~y:1 ~c:2 ~a:3 ~b:4 5;
  f2 ?y:(Some 1) ~c:2 ~a:3 4 ~b:5;
  f2 ~y:1 ~c:2 ~b:3 ~a:4 5;
  f2 ?y:(Some 1) ~c:2 ~b:3 4 ~a:5;
  f2 ~y:1 ~c:2 3 ~a:4 ~b:5;
])
let () = print_endline (String.concat " " [
  f2 ?y:(Some 1) ~c:2 3 ~b:4 ~a:5;
  f2 ~a:1 ~b:2 3 ~c:4 ~x:5 ~y:6;
  f2 ~a:1 ~b:2 3 ~c:4 ?y:(Some 5) ?x:(Some 6);
  f2 ~a:1 ~b:2 3 ~x:4 ~c:5 ~y:6;
  f2 ~a:1 ~b:2 3 ?x:(Some 4) ?y:(Some 5) ~c:6;
  f2 ~a:1 ~b:2 3 ~y:4 ~c:5 ~x:6;
  f2 ~a:1 ~b:2 3 ?y:(Some 4) ?x:(Some 5) ~c:6;
  f2 ~a:1 ~b:2 ~c:3 4 ~x:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 ~a:1 ~b:2 ~c:3 4 ?y:(Some 5) ?x:(Some 6);
  f2 ~a:1 ~b:2 ~c:3 ~x:4 5 ~y:6;
  f2 ~a:1 ~b:2 ~c:3 ?x:(Some 4) ?y:(Some 5) 6;
  f2 ~a:1 ~b:2 ~c:3 ~y:4 5 ~x:6;
  f2 ~a:1 ~b:2 ~c:3 ?y:(Some 4) ?x:(Some 5) 6;
  f2 ~a:1 ~b:2 ~x:3 4 ~c:5 ~y:6;
  f2 ~a:1 ~b:2 ?x:(Some 3) 4 ?y:(Some 5) ~c:6;
  f2 ~a:1 ~b:2 ~x:3 ~c:4 5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 ~a:1 ~b:2 ?x:(Some 3) ~c:4 ?y:(Some 5) 6;
  f2 ~a:1 ~b:2 ~x:3 ~y:4 5 ~c:6;
  f2 ~a:1 ~b:2 ?x:(Some 3) ?y:(Some 4) ~c:5 6;
  f2 ~a:1 ~b:2 ~y:3 4 ~c:5 ~x:6;
  f2 ~a:1 ~b:2 ?y:(Some 3) 4 ?x:(Some 5) ~c:6;
  f2 ~a:1 ~b:2 ~y:3 ~c:4 5 ~x:6;
  f2 ~a:1 ~b:2 ?y:(Some 3) ~c:4 ?x:(Some 5) 6;
  f2 ~a:1 ~b:2 ~y:3 ~x:4 5 ~c:6;
])
let () = print_endline (String.concat " " [
  f2 ~a:1 ~b:2 ?y:(Some 3) ?x:(Some 4) ~c:5 6;
  f2 ~a:1 2 ~b:3 ~c:4 ~x:5 ~y:6;
  f2 ~a:1 2 ~b:3 ~c:4 ?y:(Some 5) ?x:(Some 6);
  f2 ~a:1 2 ~b:3 ~x:4 ~c:5 ~y:6;
  f2 ~a:1 2 ~b:3 ?x:(Some 4) ?y:(Some 5) ~c:6;
  f2 ~a:1 2 ~b:3 ~y:4 ~c:5 ~x:6;
  f2 ~a:1 2 ~b:3 ?y:(Some 4) ?x:(Some 5) ~c:6;
  f2 ~a:1 2 ~c:3 ~b:4 ~x:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 ~a:1 2 ~c:3 ~b:4 ?y:(Some 5) ?x:(Some 6);
  f2 ~a:1 2 ~c:3 ~x:4 ~b:5 ~y:6;
  f2 ~a:1 2 ~c:3 ?x:(Some 4) ?y:(Some 5) ~b:6;
  f2 ~a:1 2 ~c:3 ~y:4 ~b:5 ~x:6;
  f2 ~a:1 2 ~c:3 ?y:(Some 4) ?x:(Some 5) ~b:6;
  f2 ~a:1 2 ~x:3 ~b:4 ~c:5 ~y:6;
  f2 ~a:1 2 ?x:(Some 3) ~b:4 ?y:(Some 5) ~c:6;
  f2 ~a:1 2 ~x:3 ~c:4 ~b:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 ~a:1 2 ?x:(Some 3) ~c:4 ?y:(Some 5) ~b:6;
  f2 ~a:1 2 ~x:3 ~y:4 ~b:5 ~c:6;
  f2 ~a:1 2 ?x:(Some 3) ?y:(Some 4) ~c:5 ~b:6;
  f2 ~a:1 2 ~y:3 ~b:4 ~c:5 ~x:6;
  f2 ~a:1 2 ?y:(Some 3) ~b:4 ?x:(Some 5) ~c:6;
  f2 ~a:1 2 ~y:3 ~c:4 ~b:5 ~x:6;
  f2 ~a:1 2 ?y:(Some 3) ~c:4 ?x:(Some 5) ~b:6;
  f2 ~a:1 2 ~y:3 ~x:4 ~b:5 ~c:6;
])
let () = print_endline (String.concat " " [
  f2 ~a:1 2 ?y:(Some 3) ?x:(Some 4) ~c:5 ~b:6;
  f2 ~a:1 ~c:2 ~b:3 4 ~x:5 ~y:6;
  f2 ~a:1 ~c:2 ~b:3 4 ?y:(Some 5) ?x:(Some 6);
  f2 ~a:1 ~c:2 ~b:3 ~x:4 5 ~y:6;
  f2 ~a:1 ~c:2 ~b:3 ?x:(Some 4) ?y:(Some 5) 6;
  f2 ~a:1 ~c:2 ~b:3 ~y:4 5 ~x:6;
  f2 ~a:1 ~c:2 ~b:3 ?y:(Some 4) ?x:(Some 5) 6;
  f2 ~a:1 ~c:2 3 ~b:4 ~x:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 ~a:1 ~c:2 3 ~b:4 ?y:(Some 5) ?x:(Some 6);
  f2 ~a:1 ~c:2 3 ~x:4 ~b:5 ~y:6;
  f2 ~a:1 ~c:2 3 ?x:(Some 4) ?y:(Some 5) ~b:6;
  f2 ~a:1 ~c:2 3 ~y:4 ~b:5 ~x:6;
  f2 ~a:1 ~c:2 3 ?y:(Some 4) ?x:(Some 5) ~b:6;
  f2 ~a:1 ~c:2 ~x:3 ~b:4 5 ~y:6;
  f2 ~a:1 ~c:2 ?x:(Some 3) ~b:4 ?y:(Some 5) 6;
  f2 ~a:1 ~c:2 ~x:3 4 ~b:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 ~a:1 ~c:2 ?x:(Some 3) 4 ?y:(Some 5) ~b:6;
  f2 ~a:1 ~c:2 ~x:3 ~y:4 ~b:5 6;
  f2 ~a:1 ~c:2 ?x:(Some 3) ?y:(Some 4) 5 ~b:6;
  f2 ~a:1 ~c:2 ~y:3 ~b:4 5 ~x:6;
  f2 ~a:1 ~c:2 ?y:(Some 3) ~b:4 ?x:(Some 5) 6;
  f2 ~a:1 ~c:2 ~y:3 4 ~b:5 ~x:6;
  f2 ~a:1 ~c:2 ?y:(Some 3) 4 ?x:(Some 5) ~b:6;
  f2 ~a:1 ~c:2 ~y:3 ~x:4 ~b:5 6;
])
let () = print_endline (String.concat " " [
  f2 ~a:1 ~c:2 ?y:(Some 3) ?x:(Some 4) 5 ~b:6;
  f2 ~a:1 ~x:2 ~b:3 4 ~c:5 ~y:6;
  f2 ~a:1 ?x:(Some 2) ~b:3 4 ?y:(Some 5) ~c:6;
  f2 ~a:1 ~x:2 ~b:3 ~c:4 5 ~y:6;
  f2 ~a:1 ?x:(Some 2) ~b:3 ~c:4 ?y:(Some 5) 6;
  f2 ~a:1 ~x:2 ~b:3 ~y:4 5 ~c:6;
  f2 ~a:1 ?x:(Some 2) ~b:3 ?y:(Some 4) ~c:5 6;
  f2 ~a:1 ~x:2 3 ~b:4 ~c:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 ~a:1 ?x:(Some 2) 3 ~b:4 ?y:(Some 5) ~c:6;
  f2 ~a:1 ~x:2 3 ~c:4 ~b:5 ~y:6;
  f2 ~a:1 ?x:(Some 2) 3 ~c:4 ?y:(Some 5) ~b:6;
  f2 ~a:1 ~x:2 3 ~y:4 ~b:5 ~c:6;
  f2 ~a:1 ?x:(Some 2) 3 ?y:(Some 4) ~c:5 ~b:6;
  f2 ~a:1 ~x:2 ~c:3 ~b:4 5 ~y:6;
  f2 ~a:1 ?x:(Some 2) ~c:3 ~b:4 ?y:(Some 5) 6;
  f2 ~a:1 ~x:2 ~c:3 4 ~b:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 ~a:1 ?x:(Some 2) ~c:3 4 ?y:(Some 5) ~b:6;
  f2 ~a:1 ~x:2 ~c:3 ~y:4 ~b:5 6;
  f2 ~a:1 ?x:(Some 2) ~c:3 ?y:(Some 4) 5 ~b:6;
  f2 ~a:1 ~x:2 ~y:3 ~b:4 5 ~c:6;
  f2 ~a:1 ?x:(Some 2) ?y:(Some 3) ~b:4 ~c:5 6;
  f2 ~a:1 ~x:2 ~y:3 4 ~b:5 ~c:6;
  f2 ~a:1 ?x:(Some 2) ?y:(Some 3) 4 ~c:5 ~b:6;
  f2 ~a:1 ~x:2 ~y:3 ~c:4 ~b:5 6;
])
let () = print_endline (String.concat " " [
  f2 ~a:1 ?x:(Some 2) ?y:(Some 3) ~c:4 5 ~b:6;
  f2 ~a:1 ~y:2 ~b:3 4 ~c:5 ~x:6;
  f2 ~a:1 ?y:(Some 2) ~b:3 4 ?x:(Some 5) ~c:6;
  f2 ~a:1 ~y:2 ~b:3 ~c:4 5 ~x:6;
  f2 ~a:1 ?y:(Some 2) ~b:3 ~c:4 ?x:(Some 5) 6;
  f2 ~a:1 ~y:2 ~b:3 ~x:4 5 ~c:6;
  f2 ~a:1 ?y:(Some 2) ~b:3 ?x:(Some 4) ~c:5 6;
  f2 ~a:1 ~y:2 3 ~b:4 ~c:5 ~x:6;
])
let () = print_endline (String.concat " " [
  f2 ~a:1 ?y:(Some 2) 3 ~b:4 ?x:(Some 5) ~c:6;
  f2 ~a:1 ~y:2 3 ~c:4 ~b:5 ~x:6;
  f2 ~a:1 ?y:(Some 2) 3 ~c:4 ?x:(Some 5) ~b:6;
  f2 ~a:1 ~y:2 3 ~x:4 ~b:5 ~c:6;
  f2 ~a:1 ?y:(Some 2) 3 ?x:(Some 4) ~c:5 ~b:6;
  f2 ~a:1 ~y:2 ~c:3 ~b:4 5 ~x:6;
  f2 ~a:1 ?y:(Some 2) ~c:3 ~b:4 ?x:(Some 5) 6;
  f2 ~a:1 ~y:2 ~c:3 4 ~b:5 ~x:6;
])
let () = print_endline (String.concat " " [
  f2 ~a:1 ?y:(Some 2) ~c:3 4 ?x:(Some 5) ~b:6;
  f2 ~a:1 ~y:2 ~c:3 ~x:4 ~b:5 6;
  f2 ~a:1 ?y:(Some 2) ~c:3 ?x:(Some 4) 5 ~b:6;
  f2 ~a:1 ~y:2 ~x:3 ~b:4 5 ~c:6;
  f2 ~a:1 ?y:(Some 2) ?x:(Some 3) ~b:4 ~c:5 6;
  f2 ~a:1 ~y:2 ~x:3 4 ~b:5 ~c:6;
  f2 ~a:1 ?y:(Some 2) ?x:(Some 3) 4 ~c:5 ~b:6;
  f2 ~a:1 ~y:2 ~x:3 ~c:4 ~b:5 6;
])
let () = print_endline (String.concat " " [
  f2 ~a:1 ?y:(Some 2) ?x:(Some 3) ~c:4 5 ~b:6;
  f2 ~b:1 ~a:2 3 ~c:4 ~x:5 ~y:6;
  f2 ~b:1 ~a:2 3 ~c:4 ?y:(Some 5) ?x:(Some 6);
  f2 ~b:1 ~a:2 3 ~x:4 ~c:5 ~y:6;
  f2 ~b:1 ~a:2 3 ?x:(Some 4) ?y:(Some 5) ~c:6;
  f2 ~b:1 ~a:2 3 ~y:4 ~c:5 ~x:6;
  f2 ~b:1 ~a:2 3 ?y:(Some 4) ?x:(Some 5) ~c:6;
  f2 ~b:1 ~a:2 ~c:3 4 ~x:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 ~b:1 ~a:2 ~c:3 4 ?y:(Some 5) ?x:(Some 6);
  f2 ~b:1 ~a:2 ~c:3 ~x:4 5 ~y:6;
  f2 ~b:1 ~a:2 ~c:3 ?x:(Some 4) ?y:(Some 5) 6;
  f2 ~b:1 ~a:2 ~c:3 ~y:4 5 ~x:6;
  f2 ~b:1 ~a:2 ~c:3 ?y:(Some 4) ?x:(Some 5) 6;
  f2 ~b:1 ~a:2 ~x:3 4 ~c:5 ~y:6;
  f2 ~b:1 ~a:2 ?x:(Some 3) 4 ?y:(Some 5) ~c:6;
  f2 ~b:1 ~a:2 ~x:3 ~c:4 5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 ~b:1 ~a:2 ?x:(Some 3) ~c:4 ?y:(Some 5) 6;
  f2 ~b:1 ~a:2 ~x:3 ~y:4 5 ~c:6;
  f2 ~b:1 ~a:2 ?x:(Some 3) ?y:(Some 4) ~c:5 6;
  f2 ~b:1 ~a:2 ~y:3 4 ~c:5 ~x:6;
  f2 ~b:1 ~a:2 ?y:(Some 3) 4 ?x:(Some 5) ~c:6;
  f2 ~b:1 ~a:2 ~y:3 ~c:4 5 ~x:6;
  f2 ~b:1 ~a:2 ?y:(Some 3) ~c:4 ?x:(Some 5) 6;
  f2 ~b:1 ~a:2 ~y:3 ~x:4 5 ~c:6;
])
let () = print_endline (String.concat " " [
  f2 ~b:1 ~a:2 ?y:(Some 3) ?x:(Some 4) ~c:5 6;
  f2 ~b:1 2 ~a:3 ~c:4 ~x:5 ~y:6;
  f2 ~b:1 2 ~a:3 ~c:4 ?y:(Some 5) ?x:(Some 6);
  f2 ~b:1 2 ~a:3 ~x:4 ~c:5 ~y:6;
  f2 ~b:1 2 ~a:3 ?x:(Some 4) ?y:(Some 5) ~c:6;
  f2 ~b:1 2 ~a:3 ~y:4 ~c:5 ~x:6;
  f2 ~b:1 2 ~a:3 ?y:(Some 4) ?x:(Some 5) ~c:6;
  f2 ~b:1 2 ~c:3 ~a:4 ~x:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 ~b:1 2 ~c:3 ~a:4 ?y:(Some 5) ?x:(Some 6);
  f2 ~b:1 2 ~c:3 ~x:4 ~a:5 ~y:6;
  f2 ~b:1 2 ~c:3 ?x:(Some 4) ?y:(Some 5) ~a:6;
  f2 ~b:1 2 ~c:3 ~y:4 ~a:5 ~x:6;
  f2 ~b:1 2 ~c:3 ?y:(Some 4) ?x:(Some 5) ~a:6;
  f2 ~b:1 2 ~x:3 ~a:4 ~c:5 ~y:6;
  f2 ~b:1 2 ?x:(Some 3) ~a:4 ?y:(Some 5) ~c:6;
  f2 ~b:1 2 ~x:3 ~c:4 ~a:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 ~b:1 2 ?x:(Some 3) ~c:4 ?y:(Some 5) ~a:6;
  f2 ~b:1 2 ~x:3 ~y:4 ~a:5 ~c:6;
  f2 ~b:1 2 ?x:(Some 3) ?y:(Some 4) ~c:5 ~a:6;
  f2 ~b:1 2 ~y:3 ~a:4 ~c:5 ~x:6;
  f2 ~b:1 2 ?y:(Some 3) ~a:4 ?x:(Some 5) ~c:6;
  f2 ~b:1 2 ~y:3 ~c:4 ~a:5 ~x:6;
  f2 ~b:1 2 ?y:(Some 3) ~c:4 ?x:(Some 5) ~a:6;
  f2 ~b:1 2 ~y:3 ~x:4 ~a:5 ~c:6;
])
let () = print_endline (String.concat " " [
  f2 ~b:1 2 ?y:(Some 3) ?x:(Some 4) ~c:5 ~a:6;
  f2 ~b:1 ~c:2 ~a:3 4 ~x:5 ~y:6;
  f2 ~b:1 ~c:2 ~a:3 4 ?y:(Some 5) ?x:(Some 6);
  f2 ~b:1 ~c:2 ~a:3 ~x:4 5 ~y:6;
  f2 ~b:1 ~c:2 ~a:3 ?x:(Some 4) ?y:(Some 5) 6;
  f2 ~b:1 ~c:2 ~a:3 ~y:4 5 ~x:6;
  f2 ~b:1 ~c:2 ~a:3 ?y:(Some 4) ?x:(Some 5) 6;
  f2 ~b:1 ~c:2 3 ~a:4 ~x:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 ~b:1 ~c:2 3 ~a:4 ?y:(Some 5) ?x:(Some 6);
  f2 ~b:1 ~c:2 3 ~x:4 ~a:5 ~y:6;
  f2 ~b:1 ~c:2 3 ?x:(Some 4) ?y:(Some 5) ~a:6;
  f2 ~b:1 ~c:2 3 ~y:4 ~a:5 ~x:6;
  f2 ~b:1 ~c:2 3 ?y:(Some 4) ?x:(Some 5) ~a:6;
  f2 ~b:1 ~c:2 ~x:3 ~a:4 5 ~y:6;
  f2 ~b:1 ~c:2 ?x:(Some 3) ~a:4 ?y:(Some 5) 6;
  f2 ~b:1 ~c:2 ~x:3 4 ~a:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 ~b:1 ~c:2 ?x:(Some 3) 4 ?y:(Some 5) ~a:6;
  f2 ~b:1 ~c:2 ~x:3 ~y:4 ~a:5 6;
  f2 ~b:1 ~c:2 ?x:(Some 3) ?y:(Some 4) 5 ~a:6;
  f2 ~b:1 ~c:2 ~y:3 ~a:4 5 ~x:6;
  f2 ~b:1 ~c:2 ?y:(Some 3) ~a:4 ?x:(Some 5) 6;
  f2 ~b:1 ~c:2 ~y:3 4 ~a:5 ~x:6;
  f2 ~b:1 ~c:2 ?y:(Some 3) 4 ?x:(Some 5) ~a:6;
  f2 ~b:1 ~c:2 ~y:3 ~x:4 ~a:5 6;
])
let () = print_endline (String.concat " " [
  f2 ~b:1 ~c:2 ?y:(Some 3) ?x:(Some 4) 5 ~a:6;
  f2 ~b:1 ~x:2 ~a:3 4 ~c:5 ~y:6;
  f2 ~b:1 ?x:(Some 2) ~a:3 4 ?y:(Some 5) ~c:6;
  f2 ~b:1 ~x:2 ~a:3 ~c:4 5 ~y:6;
  f2 ~b:1 ?x:(Some 2) ~a:3 ~c:4 ?y:(Some 5) 6;
  f2 ~b:1 ~x:2 ~a:3 ~y:4 5 ~c:6;
  f2 ~b:1 ?x:(Some 2) ~a:3 ?y:(Some 4) ~c:5 6;
  f2 ~b:1 ~x:2 3 ~a:4 ~c:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 ~b:1 ?x:(Some 2) 3 ~a:4 ?y:(Some 5) ~c:6;
  f2 ~b:1 ~x:2 3 ~c:4 ~a:5 ~y:6;
  f2 ~b:1 ?x:(Some 2) 3 ~c:4 ?y:(Some 5) ~a:6;
  f2 ~b:1 ~x:2 3 ~y:4 ~a:5 ~c:6;
  f2 ~b:1 ?x:(Some 2) 3 ?y:(Some 4) ~c:5 ~a:6;
  f2 ~b:1 ~x:2 ~c:3 ~a:4 5 ~y:6;
  f2 ~b:1 ?x:(Some 2) ~c:3 ~a:4 ?y:(Some 5) 6;
  f2 ~b:1 ~x:2 ~c:3 4 ~a:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 ~b:1 ?x:(Some 2) ~c:3 4 ?y:(Some 5) ~a:6;
  f2 ~b:1 ~x:2 ~c:3 ~y:4 ~a:5 6;
  f2 ~b:1 ?x:(Some 2) ~c:3 ?y:(Some 4) 5 ~a:6;
  f2 ~b:1 ~x:2 ~y:3 ~a:4 5 ~c:6;
  f2 ~b:1 ?x:(Some 2) ?y:(Some 3) ~a:4 ~c:5 6;
  f2 ~b:1 ~x:2 ~y:3 4 ~a:5 ~c:6;
  f2 ~b:1 ?x:(Some 2) ?y:(Some 3) 4 ~c:5 ~a:6;
  f2 ~b:1 ~x:2 ~y:3 ~c:4 ~a:5 6;
])
let () = print_endline (String.concat " " [
  f2 ~b:1 ?x:(Some 2) ?y:(Some 3) ~c:4 5 ~a:6;
  f2 ~b:1 ~y:2 ~a:3 4 ~c:5 ~x:6;
  f2 ~b:1 ?y:(Some 2) ~a:3 4 ?x:(Some 5) ~c:6;
  f2 ~b:1 ~y:2 ~a:3 ~c:4 5 ~x:6;
  f2 ~b:1 ?y:(Some 2) ~a:3 ~c:4 ?x:(Some 5) 6;
  f2 ~b:1 ~y:2 ~a:3 ~x:4 5 ~c:6;
  f2 ~b:1 ?y:(Some 2) ~a:3 ?x:(Some 4) ~c:5 6;
  f2 ~b:1 ~y:2 3 ~a:4 ~c:5 ~x:6;
])
let () = print_endline (String.concat " " [
  f2 ~b:1 ?y:(Some 2) 3 ~a:4 ?x:(Some 5) ~c:6;
  f2 ~b:1 ~y:2 3 ~c:4 ~a:5 ~x:6;
  f2 ~b:1 ?y:(Some 2) 3 ~c:4 ?x:(Some 5) ~a:6;
  f2 ~b:1 ~y:2 3 ~x:4 ~a:5 ~c:6;
  f2 ~b:1 ?y:(Some 2) 3 ?x:(Some 4) ~c:5 ~a:6;
  f2 ~b:1 ~y:2 ~c:3 ~a:4 5 ~x:6;
  f2 ~b:1 ?y:(Some 2) ~c:3 ~a:4 ?x:(Some 5) 6;
  f2 ~b:1 ~y:2 ~c:3 4 ~a:5 ~x:6;
])
let () = print_endline (String.concat " " [
  f2 ~b:1 ?y:(Some 2) ~c:3 4 ?x:(Some 5) ~a:6;
  f2 ~b:1 ~y:2 ~c:3 ~x:4 ~a:5 6;
  f2 ~b:1 ?y:(Some 2) ~c:3 ?x:(Some 4) 5 ~a:6;
  f2 ~b:1 ~y:2 ~x:3 ~a:4 5 ~c:6;
  f2 ~b:1 ?y:(Some 2) ?x:(Some 3) ~a:4 ~c:5 6;
  f2 ~b:1 ~y:2 ~x:3 4 ~a:5 ~c:6;
  f2 ~b:1 ?y:(Some 2) ?x:(Some 3) 4 ~c:5 ~a:6;
  f2 ~b:1 ~y:2 ~x:3 ~c:4 ~a:5 6;
])
let () = print_endline (String.concat " " [
  f2 ~b:1 ?y:(Some 2) ?x:(Some 3) ~c:4 5 ~a:6;
  f2 1 ~a:2 ~b:3 ~c:4 ~x:5 ~y:6;
  f2 1 ~a:2 ~b:3 ~c:4 ?y:(Some 5) ?x:(Some 6);
  f2 1 ~a:2 ~b:3 ~x:4 ~c:5 ~y:6;
  f2 1 ~a:2 ~b:3 ?x:(Some 4) ?y:(Some 5) ~c:6;
  f2 1 ~a:2 ~b:3 ~y:4 ~c:5 ~x:6;
  f2 1 ~a:2 ~b:3 ?y:(Some 4) ?x:(Some 5) ~c:6;
  f2 1 ~a:2 ~c:3 ~b:4 ~x:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 1 ~a:2 ~c:3 ~b:4 ?y:(Some 5) ?x:(Some 6);
  f2 1 ~a:2 ~c:3 ~x:4 ~b:5 ~y:6;
  f2 1 ~a:2 ~c:3 ?x:(Some 4) ?y:(Some 5) ~b:6;
  f2 1 ~a:2 ~c:3 ~y:4 ~b:5 ~x:6;
  f2 1 ~a:2 ~c:3 ?y:(Some 4) ?x:(Some 5) ~b:6;
  f2 1 ~a:2 ~x:3 ~b:4 ~c:5 ~y:6;
  f2 1 ~a:2 ?x:(Some 3) ~b:4 ?y:(Some 5) ~c:6;
  f2 1 ~a:2 ~x:3 ~c:4 ~b:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 1 ~a:2 ?x:(Some 3) ~c:4 ?y:(Some 5) ~b:6;
  f2 1 ~a:2 ~x:3 ~y:4 ~b:5 ~c:6;
  f2 1 ~a:2 ?x:(Some 3) ?y:(Some 4) ~c:5 ~b:6;
  f2 1 ~a:2 ~y:3 ~b:4 ~c:5 ~x:6;
  f2 1 ~a:2 ?y:(Some 3) ~b:4 ?x:(Some 5) ~c:6;
  f2 1 ~a:2 ~y:3 ~c:4 ~b:5 ~x:6;
  f2 1 ~a:2 ?y:(Some 3) ~c:4 ?x:(Some 5) ~b:6;
  f2 1 ~a:2 ~y:3 ~x:4 ~b:5 ~c:6;
])
let () = print_endline (String.concat " " [
  f2 1 ~a:2 ?y:(Some 3) ?x:(Some 4) ~c:5 ~b:6;
  f2 1 ~b:2 ~a:3 ~c:4 ~x:5 ~y:6;
  f2 1 ~b:2 ~a:3 ~c:4 ?y:(Some 5) ?x:(Some 6);
  f2 1 ~b:2 ~a:3 ~x:4 ~c:5 ~y:6;
  f2 1 ~b:2 ~a:3 ?x:(Some 4) ?y:(Some 5) ~c:6;
  f2 1 ~b:2 ~a:3 ~y:4 ~c:5 ~x:6;
  f2 1 ~b:2 ~a:3 ?y:(Some 4) ?x:(Some 5) ~c:6;
  f2 1 ~b:2 ~c:3 ~a:4 ~x:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 1 ~b:2 ~c:3 ~a:4 ?y:(Some 5) ?x:(Some 6);
  f2 1 ~b:2 ~c:3 ~x:4 ~a:5 ~y:6;
  f2 1 ~b:2 ~c:3 ?x:(Some 4) ?y:(Some 5) ~a:6;
  f2 1 ~b:2 ~c:3 ~y:4 ~a:5 ~x:6;
  f2 1 ~b:2 ~c:3 ?y:(Some 4) ?x:(Some 5) ~a:6;
  f2 1 ~b:2 ~x:3 ~a:4 ~c:5 ~y:6;
  f2 1 ~b:2 ?x:(Some 3) ~a:4 ?y:(Some 5) ~c:6;
  f2 1 ~b:2 ~x:3 ~c:4 ~a:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 1 ~b:2 ?x:(Some 3) ~c:4 ?y:(Some 5) ~a:6;
  f2 1 ~b:2 ~x:3 ~y:4 ~a:5 ~c:6;
  f2 1 ~b:2 ?x:(Some 3) ?y:(Some 4) ~c:5 ~a:6;
  f2 1 ~b:2 ~y:3 ~a:4 ~c:5 ~x:6;
  f2 1 ~b:2 ?y:(Some 3) ~a:4 ?x:(Some 5) ~c:6;
  f2 1 ~b:2 ~y:3 ~c:4 ~a:5 ~x:6;
  f2 1 ~b:2 ?y:(Some 3) ~c:4 ?x:(Some 5) ~a:6;
  f2 1 ~b:2 ~y:3 ~x:4 ~a:5 ~c:6;
])
let () = print_endline (String.concat " " [
  f2 1 ~b:2 ?y:(Some 3) ?x:(Some 4) ~c:5 ~a:6;
  f2 1 ~c:2 ~a:3 ~b:4 ~x:5 ~y:6;
  f2 1 ~c:2 ~a:3 ~b:4 ?y:(Some 5) ?x:(Some 6);
  f2 1 ~c:2 ~a:3 ~x:4 ~b:5 ~y:6;
  f2 1 ~c:2 ~a:3 ?x:(Some 4) ?y:(Some 5) ~b:6;
  f2 1 ~c:2 ~a:3 ~y:4 ~b:5 ~x:6;
  f2 1 ~c:2 ~a:3 ?y:(Some 4) ?x:(Some 5) ~b:6;
  f2 1 ~c:2 ~b:3 ~a:4 ~x:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 1 ~c:2 ~b:3 ~a:4 ?y:(Some 5) ?x:(Some 6);
  f2 1 ~c:2 ~b:3 ~x:4 ~a:5 ~y:6;
  f2 1 ~c:2 ~b:3 ?x:(Some 4) ?y:(Some 5) ~a:6;
  f2 1 ~c:2 ~b:3 ~y:4 ~a:5 ~x:6;
  f2 1 ~c:2 ~b:3 ?y:(Some 4) ?x:(Some 5) ~a:6;
  f2 1 ~c:2 ~x:3 ~a:4 ~b:5 ~y:6;
  f2 1 ~c:2 ?x:(Some 3) ~a:4 ?y:(Some 5) ~b:6;
  f2 1 ~c:2 ~x:3 ~b:4 ~a:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 1 ~c:2 ?x:(Some 3) ~b:4 ?y:(Some 5) ~a:6;
  f2 1 ~c:2 ~x:3 ~y:4 ~a:5 ~b:6;
  f2 1 ~c:2 ?x:(Some 3) ?y:(Some 4) ~b:5 ~a:6;
  f2 1 ~c:2 ~y:3 ~a:4 ~b:5 ~x:6;
  f2 1 ~c:2 ?y:(Some 3) ~a:4 ?x:(Some 5) ~b:6;
  f2 1 ~c:2 ~y:3 ~b:4 ~a:5 ~x:6;
  f2 1 ~c:2 ?y:(Some 3) ~b:4 ?x:(Some 5) ~a:6;
  f2 1 ~c:2 ~y:3 ~x:4 ~a:5 ~b:6;
])
let () = print_endline (String.concat " " [
  f2 1 ~c:2 ?y:(Some 3) ?x:(Some 4) ~b:5 ~a:6;
  f2 1 ~x:2 ~a:3 ~b:4 ~c:5 ~y:6;
  f2 1 ?x:(Some 2) ~a:3 ~b:4 ?y:(Some 5) ~c:6;
  f2 1 ~x:2 ~a:3 ~c:4 ~b:5 ~y:6;
  f2 1 ?x:(Some 2) ~a:3 ~c:4 ?y:(Some 5) ~b:6;
  f2 1 ~x:2 ~a:3 ~y:4 ~b:5 ~c:6;
  f2 1 ?x:(Some 2) ~a:3 ?y:(Some 4) ~c:5 ~b:6;
  f2 1 ~x:2 ~b:3 ~a:4 ~c:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 1 ?x:(Some 2) ~b:3 ~a:4 ?y:(Some 5) ~c:6;
  f2 1 ~x:2 ~b:3 ~c:4 ~a:5 ~y:6;
  f2 1 ?x:(Some 2) ~b:3 ~c:4 ?y:(Some 5) ~a:6;
  f2 1 ~x:2 ~b:3 ~y:4 ~a:5 ~c:6;
  f2 1 ?x:(Some 2) ~b:3 ?y:(Some 4) ~c:5 ~a:6;
  f2 1 ~x:2 ~c:3 ~a:4 ~b:5 ~y:6;
  f2 1 ?x:(Some 2) ~c:3 ~a:4 ?y:(Some 5) ~b:6;
  f2 1 ~x:2 ~c:3 ~b:4 ~a:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 1 ?x:(Some 2) ~c:3 ~b:4 ?y:(Some 5) ~a:6;
  f2 1 ~x:2 ~c:3 ~y:4 ~a:5 ~b:6;
  f2 1 ?x:(Some 2) ~c:3 ?y:(Some 4) ~b:5 ~a:6;
  f2 1 ~x:2 ~y:3 ~a:4 ~b:5 ~c:6;
  f2 1 ?x:(Some 2) ?y:(Some 3) ~a:4 ~c:5 ~b:6;
  f2 1 ~x:2 ~y:3 ~b:4 ~a:5 ~c:6;
  f2 1 ?x:(Some 2) ?y:(Some 3) ~b:4 ~c:5 ~a:6;
  f2 1 ~x:2 ~y:3 ~c:4 ~a:5 ~b:6;
])
let () = print_endline (String.concat " " [
  f2 1 ?x:(Some 2) ?y:(Some 3) ~c:4 ~b:5 ~a:6;
  f2 1 ~y:2 ~a:3 ~b:4 ~c:5 ~x:6;
  f2 1 ?y:(Some 2) ~a:3 ~b:4 ?x:(Some 5) ~c:6;
  f2 1 ~y:2 ~a:3 ~c:4 ~b:5 ~x:6;
  f2 1 ?y:(Some 2) ~a:3 ~c:4 ?x:(Some 5) ~b:6;
  f2 1 ~y:2 ~a:3 ~x:4 ~b:5 ~c:6;
  f2 1 ?y:(Some 2) ~a:3 ?x:(Some 4) ~c:5 ~b:6;
  f2 1 ~y:2 ~b:3 ~a:4 ~c:5 ~x:6;
])
let () = print_endline (String.concat " " [
  f2 1 ?y:(Some 2) ~b:3 ~a:4 ?x:(Some 5) ~c:6;
  f2 1 ~y:2 ~b:3 ~c:4 ~a:5 ~x:6;
  f2 1 ?y:(Some 2) ~b:3 ~c:4 ?x:(Some 5) ~a:6;
  f2 1 ~y:2 ~b:3 ~x:4 ~a:5 ~c:6;
  f2 1 ?y:(Some 2) ~b:3 ?x:(Some 4) ~c:5 ~a:6;
  f2 1 ~y:2 ~c:3 ~a:4 ~b:5 ~x:6;
  f2 1 ?y:(Some 2) ~c:3 ~a:4 ?x:(Some 5) ~b:6;
  f2 1 ~y:2 ~c:3 ~b:4 ~a:5 ~x:6;
])
let () = print_endline (String.concat " " [
  f2 1 ?y:(Some 2) ~c:3 ~b:4 ?x:(Some 5) ~a:6;
  f2 1 ~y:2 ~c:3 ~x:4 ~a:5 ~b:6;
  f2 1 ?y:(Some 2) ~c:3 ?x:(Some 4) ~b:5 ~a:6;
  f2 1 ~y:2 ~x:3 ~a:4 ~b:5 ~c:6;
  f2 1 ?y:(Some 2) ?x:(Some 3) ~a:4 ~c:5 ~b:6;
  f2 1 ~y:2 ~x:3 ~b:4 ~a:5 ~c:6;
  f2 1 ?y:(Some 2) ?x:(Some 3) ~b:4 ~c:5 ~a:6;
  f2 1 ~y:2 ~x:3 ~c:4 ~a:5 ~b:6;
])
let () = print_endline (String.concat " " [
  f2 1 ?y:(Some 2) ?x:(Some 3) ~c:4 ~b:5 ~a:6;
  f2 ~c:1 ~a:2 ~b:3 4 ~x:5 ~y:6;
  f2 ~c:1 ~a:2 ~b:3 4 ?y:(Some 5) ?x:(Some 6);
  f2 ~c:1 ~a:2 ~b:3 ~x:4 5 ~y:6;
  f2 ~c:1 ~a:2 ~b:3 ?x:(Some 4) ?y:(Some 5) 6;
  f2 ~c:1 ~a:2 ~b:3 ~y:4 5 ~x:6;
  f2 ~c:1 ~a:2 ~b:3 ?y:(Some 4) ?x:(Some 5) 6;
  f2 ~c:1 ~a:2 3 ~b:4 ~x:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 ~c:1 ~a:2 3 ~b:4 ?y:(Some 5) ?x:(Some 6);
  f2 ~c:1 ~a:2 3 ~x:4 ~b:5 ~y:6;
  f2 ~c:1 ~a:2 3 ?x:(Some 4) ?y:(Some 5) ~b:6;
  f2 ~c:1 ~a:2 3 ~y:4 ~b:5 ~x:6;
  f2 ~c:1 ~a:2 3 ?y:(Some 4) ?x:(Some 5) ~b:6;
  f2 ~c:1 ~a:2 ~x:3 ~b:4 5 ~y:6;
  f2 ~c:1 ~a:2 ?x:(Some 3) ~b:4 ?y:(Some 5) 6;
  f2 ~c:1 ~a:2 ~x:3 4 ~b:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 ~c:1 ~a:2 ?x:(Some 3) 4 ?y:(Some 5) ~b:6;
  f2 ~c:1 ~a:2 ~x:3 ~y:4 ~b:5 6;
  f2 ~c:1 ~a:2 ?x:(Some 3) ?y:(Some 4) 5 ~b:6;
  f2 ~c:1 ~a:2 ~y:3 ~b:4 5 ~x:6;
  f2 ~c:1 ~a:2 ?y:(Some 3) ~b:4 ?x:(Some 5) 6;
  f2 ~c:1 ~a:2 ~y:3 4 ~b:5 ~x:6;
  f2 ~c:1 ~a:2 ?y:(Some 3) 4 ?x:(Some 5) ~b:6;
  f2 ~c:1 ~a:2 ~y:3 ~x:4 ~b:5 6;
])
let () = print_endline (String.concat " " [
  f2 ~c:1 ~a:2 ?y:(Some 3) ?x:(Some 4) 5 ~b:6;
  f2 ~c:1 ~b:2 ~a:3 4 ~x:5 ~y:6;
  f2 ~c:1 ~b:2 ~a:3 4 ?y:(Some 5) ?x:(Some 6);
  f2 ~c:1 ~b:2 ~a:3 ~x:4 5 ~y:6;
  f2 ~c:1 ~b:2 ~a:3 ?x:(Some 4) ?y:(Some 5) 6;
  f2 ~c:1 ~b:2 ~a:3 ~y:4 5 ~x:6;
  f2 ~c:1 ~b:2 ~a:3 ?y:(Some 4) ?x:(Some 5) 6;
  f2 ~c:1 ~b:2 3 ~a:4 ~x:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 ~c:1 ~b:2 3 ~a:4 ?y:(Some 5) ?x:(Some 6);
  f2 ~c:1 ~b:2 3 ~x:4 ~a:5 ~y:6;
  f2 ~c:1 ~b:2 3 ?x:(Some 4) ?y:(Some 5) ~a:6;
  f2 ~c:1 ~b:2 3 ~y:4 ~a:5 ~x:6;
  f2 ~c:1 ~b:2 3 ?y:(Some 4) ?x:(Some 5) ~a:6;
  f2 ~c:1 ~b:2 ~x:3 ~a:4 5 ~y:6;
  f2 ~c:1 ~b:2 ?x:(Some 3) ~a:4 ?y:(Some 5) 6;
  f2 ~c:1 ~b:2 ~x:3 4 ~a:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 ~c:1 ~b:2 ?x:(Some 3) 4 ?y:(Some 5) ~a:6;
  f2 ~c:1 ~b:2 ~x:3 ~y:4 ~a:5 6;
  f2 ~c:1 ~b:2 ?x:(Some 3) ?y:(Some 4) 5 ~a:6;
  f2 ~c:1 ~b:2 ~y:3 ~a:4 5 ~x:6;
  f2 ~c:1 ~b:2 ?y:(Some 3) ~a:4 ?x:(Some 5) 6;
  f2 ~c:1 ~b:2 ~y:3 4 ~a:5 ~x:6;
  f2 ~c:1 ~b:2 ?y:(Some 3) 4 ?x:(Some 5) ~a:6;
  f2 ~c:1 ~b:2 ~y:3 ~x:4 ~a:5 6;
])
let () = print_endline (String.concat " " [
  f2 ~c:1 ~b:2 ?y:(Some 3) ?x:(Some 4) 5 ~a:6;
  f2 ~c:1 2 ~a:3 ~b:4 ~x:5 ~y:6;
  f2 ~c:1 2 ~a:3 ~b:4 ?y:(Some 5) ?x:(Some 6);
  f2 ~c:1 2 ~a:3 ~x:4 ~b:5 ~y:6;
  f2 ~c:1 2 ~a:3 ?x:(Some 4) ?y:(Some 5) ~b:6;
  f2 ~c:1 2 ~a:3 ~y:4 ~b:5 ~x:6;
  f2 ~c:1 2 ~a:3 ?y:(Some 4) ?x:(Some 5) ~b:6;
  f2 ~c:1 2 ~b:3 ~a:4 ~x:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 ~c:1 2 ~b:3 ~a:4 ?y:(Some 5) ?x:(Some 6);
  f2 ~c:1 2 ~b:3 ~x:4 ~a:5 ~y:6;
  f2 ~c:1 2 ~b:3 ?x:(Some 4) ?y:(Some 5) ~a:6;
  f2 ~c:1 2 ~b:3 ~y:4 ~a:5 ~x:6;
  f2 ~c:1 2 ~b:3 ?y:(Some 4) ?x:(Some 5) ~a:6;
  f2 ~c:1 2 ~x:3 ~a:4 ~b:5 ~y:6;
  f2 ~c:1 2 ?x:(Some 3) ~a:4 ?y:(Some 5) ~b:6;
  f2 ~c:1 2 ~x:3 ~b:4 ~a:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 ~c:1 2 ?x:(Some 3) ~b:4 ?y:(Some 5) ~a:6;
  f2 ~c:1 2 ~x:3 ~y:4 ~a:5 ~b:6;
  f2 ~c:1 2 ?x:(Some 3) ?y:(Some 4) ~b:5 ~a:6;
  f2 ~c:1 2 ~y:3 ~a:4 ~b:5 ~x:6;
  f2 ~c:1 2 ?y:(Some 3) ~a:4 ?x:(Some 5) ~b:6;
  f2 ~c:1 2 ~y:3 ~b:4 ~a:5 ~x:6;
  f2 ~c:1 2 ?y:(Some 3) ~b:4 ?x:(Some 5) ~a:6;
  f2 ~c:1 2 ~y:3 ~x:4 ~a:5 ~b:6;
])
let () = print_endline (String.concat " " [
  f2 ~c:1 2 ?y:(Some 3) ?x:(Some 4) ~b:5 ~a:6;
  f2 ~c:1 ~x:2 ~a:3 ~b:4 5 ~y:6;
  f2 ~c:1 ?x:(Some 2) ~a:3 ~b:4 ?y:(Some 5) 6;
  f2 ~c:1 ~x:2 ~a:3 4 ~b:5 ~y:6;
  f2 ~c:1 ?x:(Some 2) ~a:3 4 ?y:(Some 5) ~b:6;
  f2 ~c:1 ~x:2 ~a:3 ~y:4 ~b:5 6;
  f2 ~c:1 ?x:(Some 2) ~a:3 ?y:(Some 4) 5 ~b:6;
  f2 ~c:1 ~x:2 ~b:3 ~a:4 5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 ~c:1 ?x:(Some 2) ~b:3 ~a:4 ?y:(Some 5) 6;
  f2 ~c:1 ~x:2 ~b:3 4 ~a:5 ~y:6;
  f2 ~c:1 ?x:(Some 2) ~b:3 4 ?y:(Some 5) ~a:6;
  f2 ~c:1 ~x:2 ~b:3 ~y:4 ~a:5 6;
  f2 ~c:1 ?x:(Some 2) ~b:3 ?y:(Some 4) 5 ~a:6;
  f2 ~c:1 ~x:2 3 ~a:4 ~b:5 ~y:6;
  f2 ~c:1 ?x:(Some 2) 3 ~a:4 ?y:(Some 5) ~b:6;
  f2 ~c:1 ~x:2 3 ~b:4 ~a:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 ~c:1 ?x:(Some 2) 3 ~b:4 ?y:(Some 5) ~a:6;
  f2 ~c:1 ~x:2 3 ~y:4 ~a:5 ~b:6;
  f2 ~c:1 ?x:(Some 2) 3 ?y:(Some 4) ~b:5 ~a:6;
  f2 ~c:1 ~x:2 ~y:3 ~a:4 ~b:5 6;
  f2 ~c:1 ?x:(Some 2) ?y:(Some 3) ~a:4 5 ~b:6;
  f2 ~c:1 ~x:2 ~y:3 ~b:4 ~a:5 6;
  f2 ~c:1 ?x:(Some 2) ?y:(Some 3) ~b:4 5 ~a:6;
  f2 ~c:1 ~x:2 ~y:3 4 ~a:5 ~b:6;
])
let () = print_endline (String.concat " " [
  f2 ~c:1 ?x:(Some 2) ?y:(Some 3) 4 ~b:5 ~a:6;
  f2 ~c:1 ~y:2 ~a:3 ~b:4 5 ~x:6;
  f2 ~c:1 ?y:(Some 2) ~a:3 ~b:4 ?x:(Some 5) 6;
  f2 ~c:1 ~y:2 ~a:3 4 ~b:5 ~x:6;
  f2 ~c:1 ?y:(Some 2) ~a:3 4 ?x:(Some 5) ~b:6;
  f2 ~c:1 ~y:2 ~a:3 ~x:4 ~b:5 6;
  f2 ~c:1 ?y:(Some 2) ~a:3 ?x:(Some 4) 5 ~b:6;
  f2 ~c:1 ~y:2 ~b:3 ~a:4 5 ~x:6;
])
let () = print_endline (String.concat " " [
  f2 ~c:1 ?y:(Some 2) ~b:3 ~a:4 ?x:(Some 5) 6;
  f2 ~c:1 ~y:2 ~b:3 4 ~a:5 ~x:6;
  f2 ~c:1 ?y:(Some 2) ~b:3 4 ?x:(Some 5) ~a:6;
  f2 ~c:1 ~y:2 ~b:3 ~x:4 ~a:5 6;
  f2 ~c:1 ?y:(Some 2) ~b:3 ?x:(Some 4) 5 ~a:6;
  f2 ~c:1 ~y:2 3 ~a:4 ~b:5 ~x:6;
  f2 ~c:1 ?y:(Some 2) 3 ~a:4 ?x:(Some 5) ~b:6;
  f2 ~c:1 ~y:2 3 ~b:4 ~a:5 ~x:6;
])
let () = print_endline (String.concat " " [
  f2 ~c:1 ?y:(Some 2) 3 ~b:4 ?x:(Some 5) ~a:6;
  f2 ~c:1 ~y:2 3 ~x:4 ~a:5 ~b:6;
  f2 ~c:1 ?y:(Some 2) 3 ?x:(Some 4) ~b:5 ~a:6;
  f2 ~c:1 ~y:2 ~x:3 ~a:4 ~b:5 6;
  f2 ~c:1 ?y:(Some 2) ?x:(Some 3) ~a:4 5 ~b:6;
  f2 ~c:1 ~y:2 ~x:3 ~b:4 ~a:5 6;
  f2 ~c:1 ?y:(Some 2) ?x:(Some 3) ~b:4 5 ~a:6;
  f2 ~c:1 ~y:2 ~x:3 4 ~a:5 ~b:6;
])
let () = print_endline (String.concat " " [
  f2 ~c:1 ?y:(Some 2) ?x:(Some 3) 4 ~b:5 ~a:6;
  f2 ~x:1 ~a:2 ~b:3 4 ~c:5 ~y:6;
  f2 ?x:(Some 1) ~a:2 ~b:3 4 ?y:(Some 5) ~c:6;
  f2 ~x:1 ~a:2 ~b:3 ~c:4 5 ~y:6;
  f2 ?x:(Some 1) ~a:2 ~b:3 ~c:4 ?y:(Some 5) 6;
  f2 ~x:1 ~a:2 ~b:3 ~y:4 5 ~c:6;
  f2 ?x:(Some 1) ~a:2 ~b:3 ?y:(Some 4) ~c:5 6;
  f2 ~x:1 ~a:2 3 ~b:4 ~c:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 ?x:(Some 1) ~a:2 3 ~b:4 ?y:(Some 5) ~c:6;
  f2 ~x:1 ~a:2 3 ~c:4 ~b:5 ~y:6;
  f2 ?x:(Some 1) ~a:2 3 ~c:4 ?y:(Some 5) ~b:6;
  f2 ~x:1 ~a:2 3 ~y:4 ~b:5 ~c:6;
  f2 ?x:(Some 1) ~a:2 3 ?y:(Some 4) ~c:5 ~b:6;
  f2 ~x:1 ~a:2 ~c:3 ~b:4 5 ~y:6;
  f2 ?x:(Some 1) ~a:2 ~c:3 ~b:4 ?y:(Some 5) 6;
  f2 ~x:1 ~a:2 ~c:3 4 ~b:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 ?x:(Some 1) ~a:2 ~c:3 4 ?y:(Some 5) ~b:6;
  f2 ~x:1 ~a:2 ~c:3 ~y:4 ~b:5 6;
  f2 ?x:(Some 1) ~a:2 ~c:3 ?y:(Some 4) 5 ~b:6;
  f2 ~x:1 ~a:2 ~y:3 ~b:4 5 ~c:6;
  f2 ?x:(Some 1) ~a:2 ?y:(Some 3) ~b:4 ~c:5 6;
  f2 ~x:1 ~a:2 ~y:3 4 ~b:5 ~c:6;
  f2 ?x:(Some 1) ~a:2 ?y:(Some 3) 4 ~c:5 ~b:6;
  f2 ~x:1 ~a:2 ~y:3 ~c:4 ~b:5 6;
])
let () = print_endline (String.concat " " [
  f2 ?x:(Some 1) ~a:2 ?y:(Some 3) ~c:4 5 ~b:6;
  f2 ~x:1 ~b:2 ~a:3 4 ~c:5 ~y:6;
  f2 ?x:(Some 1) ~b:2 ~a:3 4 ?y:(Some 5) ~c:6;
  f2 ~x:1 ~b:2 ~a:3 ~c:4 5 ~y:6;
  f2 ?x:(Some 1) ~b:2 ~a:3 ~c:4 ?y:(Some 5) 6;
  f2 ~x:1 ~b:2 ~a:3 ~y:4 5 ~c:6;
  f2 ?x:(Some 1) ~b:2 ~a:3 ?y:(Some 4) ~c:5 6;
  f2 ~x:1 ~b:2 3 ~a:4 ~c:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 ?x:(Some 1) ~b:2 3 ~a:4 ?y:(Some 5) ~c:6;
  f2 ~x:1 ~b:2 3 ~c:4 ~a:5 ~y:6;
  f2 ?x:(Some 1) ~b:2 3 ~c:4 ?y:(Some 5) ~a:6;
  f2 ~x:1 ~b:2 3 ~y:4 ~a:5 ~c:6;
  f2 ?x:(Some 1) ~b:2 3 ?y:(Some 4) ~c:5 ~a:6;
  f2 ~x:1 ~b:2 ~c:3 ~a:4 5 ~y:6;
  f2 ?x:(Some 1) ~b:2 ~c:3 ~a:4 ?y:(Some 5) 6;
  f2 ~x:1 ~b:2 ~c:3 4 ~a:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 ?x:(Some 1) ~b:2 ~c:3 4 ?y:(Some 5) ~a:6;
  f2 ~x:1 ~b:2 ~c:3 ~y:4 ~a:5 6;
  f2 ?x:(Some 1) ~b:2 ~c:3 ?y:(Some 4) 5 ~a:6;
  f2 ~x:1 ~b:2 ~y:3 ~a:4 5 ~c:6;
  f2 ?x:(Some 1) ~b:2 ?y:(Some 3) ~a:4 ~c:5 6;
  f2 ~x:1 ~b:2 ~y:3 4 ~a:5 ~c:6;
  f2 ?x:(Some 1) ~b:2 ?y:(Some 3) 4 ~c:5 ~a:6;
  f2 ~x:1 ~b:2 ~y:3 ~c:4 ~a:5 6;
])
let () = print_endline (String.concat " " [
  f2 ?x:(Some 1) ~b:2 ?y:(Some 3) ~c:4 5 ~a:6;
  f2 ~x:1 2 ~a:3 ~b:4 ~c:5 ~y:6;
  f2 ?x:(Some 1) 2 ~a:3 ~b:4 ?y:(Some 5) ~c:6;
  f2 ~x:1 2 ~a:3 ~c:4 ~b:5 ~y:6;
  f2 ?x:(Some 1) 2 ~a:3 ~c:4 ?y:(Some 5) ~b:6;
  f2 ~x:1 2 ~a:3 ~y:4 ~b:5 ~c:6;
  f2 ?x:(Some 1) 2 ~a:3 ?y:(Some 4) ~c:5 ~b:6;
  f2 ~x:1 2 ~b:3 ~a:4 ~c:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 ?x:(Some 1) 2 ~b:3 ~a:4 ?y:(Some 5) ~c:6;
  f2 ~x:1 2 ~b:3 ~c:4 ~a:5 ~y:6;
  f2 ?x:(Some 1) 2 ~b:3 ~c:4 ?y:(Some 5) ~a:6;
  f2 ~x:1 2 ~b:3 ~y:4 ~a:5 ~c:6;
  f2 ?x:(Some 1) 2 ~b:3 ?y:(Some 4) ~c:5 ~a:6;
  f2 ~x:1 2 ~c:3 ~a:4 ~b:5 ~y:6;
  f2 ?x:(Some 1) 2 ~c:3 ~a:4 ?y:(Some 5) ~b:6;
  f2 ~x:1 2 ~c:3 ~b:4 ~a:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 ?x:(Some 1) 2 ~c:3 ~b:4 ?y:(Some 5) ~a:6;
  f2 ~x:1 2 ~c:3 ~y:4 ~a:5 ~b:6;
  f2 ?x:(Some 1) 2 ~c:3 ?y:(Some 4) ~b:5 ~a:6;
  f2 ~x:1 2 ~y:3 ~a:4 ~b:5 ~c:6;
  f2 ?x:(Some 1) 2 ?y:(Some 3) ~a:4 ~c:5 ~b:6;
  f2 ~x:1 2 ~y:3 ~b:4 ~a:5 ~c:6;
  f2 ?x:(Some 1) 2 ?y:(Some 3) ~b:4 ~c:5 ~a:6;
  f2 ~x:1 2 ~y:3 ~c:4 ~a:5 ~b:6;
])
let () = print_endline (String.concat " " [
  f2 ?x:(Some 1) 2 ?y:(Some 3) ~c:4 ~b:5 ~a:6;
  f2 ~x:1 ~c:2 ~a:3 ~b:4 5 ~y:6;
  f2 ?x:(Some 1) ~c:2 ~a:3 ~b:4 ?y:(Some 5) 6;
  f2 ~x:1 ~c:2 ~a:3 4 ~b:5 ~y:6;
  f2 ?x:(Some 1) ~c:2 ~a:3 4 ?y:(Some 5) ~b:6;
  f2 ~x:1 ~c:2 ~a:3 ~y:4 ~b:5 6;
  f2 ?x:(Some 1) ~c:2 ~a:3 ?y:(Some 4) 5 ~b:6;
  f2 ~x:1 ~c:2 ~b:3 ~a:4 5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 ?x:(Some 1) ~c:2 ~b:3 ~a:4 ?y:(Some 5) 6;
  f2 ~x:1 ~c:2 ~b:3 4 ~a:5 ~y:6;
  f2 ?x:(Some 1) ~c:2 ~b:3 4 ?y:(Some 5) ~a:6;
  f2 ~x:1 ~c:2 ~b:3 ~y:4 ~a:5 6;
  f2 ?x:(Some 1) ~c:2 ~b:3 ?y:(Some 4) 5 ~a:6;
  f2 ~x:1 ~c:2 3 ~a:4 ~b:5 ~y:6;
  f2 ?x:(Some 1) ~c:2 3 ~a:4 ?y:(Some 5) ~b:6;
  f2 ~x:1 ~c:2 3 ~b:4 ~a:5 ~y:6;
])
let () = print_endline (String.concat " " [
  f2 ?x:(Some 1) ~c:2 3 ~b:4 ?y:(Some 5) ~a:6;
  f2 ~x:1 ~c:2 3 ~y:4 ~a:5 ~b:6;
  f2 ?x:(Some 1) ~c:2 3 ?y:(Some 4) ~b:5 ~a:6;
  f2 ~x:1 ~c:2 ~y:3 ~a:4 ~b:5 6;
  f2 ?x:(Some 1) ~c:2 ?y:(Some 3) ~a:4 5 ~b:6;
  f2 ~x:1 ~c:2 ~y:3 ~b:4 ~a:5 6;
  f2 ?x:(Some 1) ~c:2 ?y:(Some 3) ~b:4 5 ~a:6;
  f2 ~x:1 ~c:2 ~y:3 4 ~a:5 ~b:6;
])
let () = print_endline (String.concat " " [
  f2 ?x:(Some 1) ~c:2 ?y:(Some 3) 4 ~b:5 ~a:6;
  f2 ~x:1 ~y:2 ~a:3 ~b:4 5 ~c:6;
  f2 ?x:(Some 1) ?y:(Some 2) ~a:3 ~b:4 ~c:5 6;
  f2 ~x:1 ~y:2 ~a:3 4 ~b:5 ~c:6;
  f2 ?x:(Some 1) ?y:(Some 2) ~a:3 4 ~c:5 ~b:6;
  f2 ~x:1 ~y:2 ~a:3 ~c:4 ~b:5 6;
  f2 ?x:(Some 1) ?y:(Some 2) ~a:3 ~c:4 5 ~b:6;
  f2 ~x:1 ~y:2 ~b:3 ~a:4 5 ~c:6;
])
let () = print_endline (String.concat " " [
  f2 ?x:(Some 1) ?y:(Some 2) ~b:3 ~a:4 ~c:5 6;
  f2 ~x:1 ~y:2 ~b:3 4 ~a:5 ~c:6;
  f2 ?x:(Some 1) ?y:(Some 2) ~b:3 4 ~c:5 ~a:6;
  f2 ~x:1 ~y:2 ~b:3 ~c:4 ~a:5 6;
  f2 ?x:(Some 1) ?y:(Some 2) ~b:3 ~c:4 5 ~a:6;
  f2 ~x:1 ~y:2 3 ~a:4 ~b:5 ~c:6;
  f2 ?x:(Some 1) ?y:(Some 2) 3 ~a:4 ~c:5 ~b:6;
  f2 ~x:1 ~y:2 3 ~b:4 ~a:5 ~c:6;
])
let () = print_endline (String.concat " " [
  f2 ?x:(Some 1) ?y:(Some 2) 3 ~b:4 ~c:5 ~a:6;
  f2 ~x:1 ~y:2 3 ~c:4 ~a:5 ~b:6;
  f2 ?x:(Some 1) ?y:(Some 2) 3 ~c:4 ~b:5 ~a:6;
  f2 ~x:1 ~y:2 ~c:3 ~a:4 ~b:5 6;
  f2 ?x:(Some 1) ?y:(Some 2) ~c:3 ~a:4 5 ~b:6;
  f2 ~x:1 ~y:2 ~c:3 ~b:4 ~a:5 6;
  f2 ?x:(Some 1) ?y:(Some 2) ~c:3 ~b:4 5 ~a:6;
  f2 ~x:1 ~y:2 ~c:3 4 ~a:5 ~b:6;
])
let () = print_endline (String.concat " " [
  f2 ?x:(Some 1) ?y:(Some 2) ~c:3 4 ~b:5 ~a:6;
  f2 ~y:1 ~a:2 ~b:3 4 ~c:5 ~x:6;
  f2 ?y:(Some 1) ~a:2 ~b:3 4 ?x:(Some 5) ~c:6;
  f2 ~y:1 ~a:2 ~b:3 ~c:4 5 ~x:6;
  f2 ?y:(Some 1) ~a:2 ~b:3 ~c:4 ?x:(Some 5) 6;
  f2 ~y:1 ~a:2 ~b:3 ~x:4 5 ~c:6;
  f2 ?y:(Some 1) ~a:2 ~b:3 ?x:(Some 4) ~c:5 6;
  f2 ~y:1 ~a:2 3 ~b:4 ~c:5 ~x:6;
])
let () = print_endline (String.concat " " [
  f2 ?y:(Some 1) ~a:2 3 ~b:4 ?x:(Some 5) ~c:6;
  f2 ~y:1 ~a:2 3 ~c:4 ~b:5 ~x:6;
  f2 ?y:(Some 1) ~a:2 3 ~c:4 ?x:(Some 5) ~b:6;
  f2 ~y:1 ~a:2 3 ~x:4 ~b:5 ~c:6;
  f2 ?y:(Some 1) ~a:2 3 ?x:(Some 4) ~c:5 ~b:6;
  f2 ~y:1 ~a:2 ~c:3 ~b:4 5 ~x:6;
  f2 ?y:(Some 1) ~a:2 ~c:3 ~b:4 ?x:(Some 5) 6;
  f2 ~y:1 ~a:2 ~c:3 4 ~b:5 ~x:6;
])
let () = print_endline (String.concat " " [
  f2 ?y:(Some 1) ~a:2 ~c:3 4 ?x:(Some 5) ~b:6;
  f2 ~y:1 ~a:2 ~c:3 ~x:4 ~b:5 6;
  f2 ?y:(Some 1) ~a:2 ~c:3 ?x:(Some 4) 5 ~b:6;
  f2 ~y:1 ~a:2 ~x:3 ~b:4 5 ~c:6;
  f2 ?y:(Some 1) ~a:2 ?x:(Some 3) ~b:4 ~c:5 6;
  f2 ~y:1 ~a:2 ~x:3 4 ~b:5 ~c:6;
  f2 ?y:(Some 1) ~a:2 ?x:(Some 3) 4 ~c:5 ~b:6;
  f2 ~y:1 ~a:2 ~x:3 ~c:4 ~b:5 6;
])
let () = print_endline (String.concat " " [
  f2 ?y:(Some 1) ~a:2 ?x:(Some 3) ~c:4 5 ~b:6;
  f2 ~y:1 ~b:2 ~a:3 4 ~c:5 ~x:6;
  f2 ?y:(Some 1) ~b:2 ~a:3 4 ?x:(Some 5) ~c:6;
  f2 ~y:1 ~b:2 ~a:3 ~c:4 5 ~x:6;
  f2 ?y:(Some 1) ~b:2 ~a:3 ~c:4 ?x:(Some 5) 6;
  f2 ~y:1 ~b:2 ~a:3 ~x:4 5 ~c:6;
  f2 ?y:(Some 1) ~b:2 ~a:3 ?x:(Some 4) ~c:5 6;
  f2 ~y:1 ~b:2 3 ~a:4 ~c:5 ~x:6;
])
let () = print_endline (String.concat " " [
  f2 ?y:(Some 1) ~b:2 3 ~a:4 ?x:(Some 5) ~c:6;
  f2 ~y:1 ~b:2 3 ~c:4 ~a:5 ~x:6;
  f2 ?y:(Some 1) ~b:2 3 ~c:4 ?x:(Some 5) ~a:6;
  f2 ~y:1 ~b:2 3 ~x:4 ~a:5 ~c:6;
  f2 ?y:(Some 1) ~b:2 3 ?x:(Some 4) ~c:5 ~a:6;
  f2 ~y:1 ~b:2 ~c:3 ~a:4 5 ~x:6;
  f2 ?y:(Some 1) ~b:2 ~c:3 ~a:4 ?x:(Some 5) 6;
  f2 ~y:1 ~b:2 ~c:3 4 ~a:5 ~x:6;
])
let () = print_endline (String.concat " " [
  f2 ?y:(Some 1) ~b:2 ~c:3 4 ?x:(Some 5) ~a:6;
  f2 ~y:1 ~b:2 ~c:3 ~x:4 ~a:5 6;
  f2 ?y:(Some 1) ~b:2 ~c:3 ?x:(Some 4) 5 ~a:6;
  f2 ~y:1 ~b:2 ~x:3 ~a:4 5 ~c:6;
  f2 ?y:(Some 1) ~b:2 ?x:(Some 3) ~a:4 ~c:5 6;
  f2 ~y:1 ~b:2 ~x:3 4 ~a:5 ~c:6;
  f2 ?y:(Some 1) ~b:2 ?x:(Some 3) 4 ~c:5 ~a:6;
  f2 ~y:1 ~b:2 ~x:3 ~c:4 ~a:5 6;
])
let () = print_endline (String.concat " " [
  f2 ?y:(Some 1) ~b:2 ?x:(Some 3) ~c:4 5 ~a:6;
  f2 ~y:1 2 ~a:3 ~b:4 ~c:5 ~x:6;
  f2 ?y:(Some 1) 2 ~a:3 ~b:4 ?x:(Some 5) ~c:6;
  f2 ~y:1 2 ~a:3 ~c:4 ~b:5 ~x:6;
  f2 ?y:(Some 1) 2 ~a:3 ~c:4 ?x:(Some 5) ~b:6;
  f2 ~y:1 2 ~a:3 ~x:4 ~b:5 ~c:6;
  f2 ?y:(Some 1) 2 ~a:3 ?x:(Some 4) ~c:5 ~b:6;
  f2 ~y:1 2 ~b:3 ~a:4 ~c:5 ~x:6;
])
let () = print_endline (String.concat " " [
  f2 ?y:(Some 1) 2 ~b:3 ~a:4 ?x:(Some 5) ~c:6;
  f2 ~y:1 2 ~b:3 ~c:4 ~a:5 ~x:6;
  f2 ?y:(Some 1) 2 ~b:3 ~c:4 ?x:(Some 5) ~a:6;
  f2 ~y:1 2 ~b:3 ~x:4 ~a:5 ~c:6;
  f2 ?y:(Some 1) 2 ~b:3 ?x:(Some 4) ~c:5 ~a:6;
  f2 ~y:1 2 ~c:3 ~a:4 ~b:5 ~x:6;
  f2 ?y:(Some 1) 2 ~c:3 ~a:4 ?x:(Some 5) ~b:6;
  f2 ~y:1 2 ~c:3 ~b:4 ~a:5 ~x:6;
])
let () = print_endline (String.concat " " [
  f2 ?y:(Some 1) 2 ~c:3 ~b:4 ?x:(Some 5) ~a:6;
  f2 ~y:1 2 ~c:3 ~x:4 ~a:5 ~b:6;
  f2 ?y:(Some 1) 2 ~c:3 ?x:(Some 4) ~b:5 ~a:6;
  f2 ~y:1 2 ~x:3 ~a:4 ~b:5 ~c:6;
  f2 ?y:(Some 1) 2 ?x:(Some 3) ~a:4 ~c:5 ~b:6;
  f2 ~y:1 2 ~x:3 ~b:4 ~a:5 ~c:6;
  f2 ?y:(Some 1) 2 ?x:(Some 3) ~b:4 ~c:5 ~a:6;
  f2 ~y:1 2 ~x:3 ~c:4 ~a:5 ~b:6;
])
let () = print_endline (String.concat " " [
  f2 ?y:(Some 1) 2 ?x:(Some 3) ~c:4 ~b:5 ~a:6;
  f2 ~y:1 ~c:2 ~a:3 ~b:4 5 ~x:6;
  f2 ?y:(Some 1) ~c:2 ~a:3 ~b:4 ?x:(Some 5) 6;
  f2 ~y:1 ~c:2 ~a:3 4 ~b:5 ~x:6;
  f2 ?y:(Some 1) ~c:2 ~a:3 4 ?x:(Some 5) ~b:6;
  f2 ~y:1 ~c:2 ~a:3 ~x:4 ~b:5 6;
  f2 ?y:(Some 1) ~c:2 ~a:3 ?x:(Some 4) 5 ~b:6;
  f2 ~y:1 ~c:2 ~b:3 ~a:4 5 ~x:6;
])
let () = print_endline (String.concat " " [
  f2 ?y:(Some 1) ~c:2 ~b:3 ~a:4 ?x:(Some 5) 6;
  f2 ~y:1 ~c:2 ~b:3 4 ~a:5 ~x:6;
  f2 ?y:(Some 1) ~c:2 ~b:3 4 ?x:(Some 5) ~a:6;
  f2 ~y:1 ~c:2 ~b:3 ~x:4 ~a:5 6;
  f2 ?y:(Some 1) ~c:2 ~b:3 ?x:(Some 4) 5 ~a:6;
  f2 ~y:1 ~c:2 3 ~a:4 ~b:5 ~x:6;
  f2 ?y:(Some 1) ~c:2 3 ~a:4 ?x:(Some 5) ~b:6;
  f2 ~y:1 ~c:2 3 ~b:4 ~a:5 ~x:6;
])
let () = print_endline (String.concat " " [
  f2 ?y:(Some 1) ~c:2 3 ~b:4 ?x:(Some 5) ~a:6;
  f2 ~y:1 ~c:2 3 ~x:4 ~a:5 ~b:6;
  f2 ?y:(Some 1) ~c:2 3 ?x:(Some 4) ~b:5 ~a:6;
  f2 ~y:1 ~c:2 ~x:3 ~a:4 ~b:5 6;
  f2 ?y:(Some 1) ~c:2 ?x:(Some 3) ~a:4 5 ~b:6;
  f2 ~y:1 ~c:2 ~x:3 ~b:4 ~a:5 6;
  f2 ?y:(Some 1) ~c:2 ?x:(Some 3) ~b:4 5 ~a:6;
  f2 ~y:1 ~c:2 ~x:3 4 ~a:5 ~b:6;
])
let () = print_endline (String.concat " " [
  f2 ?y:(Some 1) ~c:2 ?x:(Some 3) 4 ~b:5 ~a:6;
  f2 ~y:1 ~x:2 ~a:3 ~b:4 5 ~c:6;
  f2 ?y:(Some 1) ?x:(Some 2) ~a:3 ~b:4 ~c:5 6;
  f2 ~y:1 ~x:2 ~a:3 4 ~b:5 ~c:6;
  f2 ?y:(Some 1) ?x:(Some 2) ~a:3 4 ~c:5 ~b:6;
  f2 ~y:1 ~x:2 ~a:3 ~c:4 ~b:5 6;
  f2 ?y:(Some 1) ?x:(Some 2) ~a:3 ~c:4 5 ~b:6;
  f2 ~y:1 ~x:2 ~b:3 ~a:4 5 ~c:6;
])
let () = print_endline (String.concat " " [
  f2 ?y:(Some 1) ?x:(Some 2) ~b:3 ~a:4 ~c:5 6;
  f2 ~y:1 ~x:2 ~b:3 4 ~a:5 ~c:6;
  f2 ?y:(Some 1) ?x:(Some 2) ~b:3 4 ~c:5 ~a:6;
  f2 ~y:1 ~x:2 ~b:3 ~c:4 ~a:5 6;
  f2 ?y:(Some 1) ?x:(Some 2) ~b:3 ~c:4 5 ~a:6;
  f2 ~y:1 ~x:2 3 ~a:4 ~b:5 ~c:6;
  f2 ?y:(Some 1) ?x:(Some 2) 3 ~a:4 ~c:5 ~b:6;
  f2 ~y:1 ~x:2 3 ~b:4 ~a:5 ~c:6;
])
let () = print_endline (String.concat " " [
  f2 ?y:(Some 1) ?x:(Some 2) 3 ~b:4 ~c:5 ~a:6;
  f2 ~y:1 ~x:2 3 ~c:4 ~a:5 ~b:6;
  f2 ?y:(Some 1) ?x:(Some 2) 3 ~c:4 ~b:5 ~a:6;
  f2 ~y:1 ~x:2 ~c:3 ~a:4 ~b:5 6;
  f2 ?y:(Some 1) ?x:(Some 2) ~c:3 ~a:4 5 ~b:6;
  f2 ~y:1 ~x:2 ~c:3 ~b:4 ~a:5 6;
  f2 ?y:(Some 1) ?x:(Some 2) ~c:3 ~b:4 5 ~a:6;
  f2 ~y:1 ~x:2 ~c:3 4 ~a:5 ~b:6;
])
let () = print_endline (String.concat " " [
  f2 ?y:(Some 1) ?x:(Some 2) ~c:3 4 ~b:5 ~a:6;
])
