let ( let* ) = Result.bind
let of_host host =
  let* name = Option.to_result ~none:"missing" host in
  print_endline ("host " ^ name);
  Ok name

let check = function
  | Ok value -> print_endline ("ok " ^ value)
  | Error reason -> print_endline ("error " ^ reason)

let () =
  check (of_host (Some "localhost"));
  check (of_host None);
  let ( let* ) n k =
    let first = k n in
    let second = k (n + 1) in
    first + second
  in
  let result =
    let* value = (print_endline "input"; 20) in
    print_int value; print_newline ();
    value + 1
  in
  print_int result; print_newline ()
