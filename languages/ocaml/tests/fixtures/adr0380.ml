module type Scheme = sig
  val normalize : string -> string
  val canonical_port : int option -> int option
end

module Generic : Scheme = struct
  let normalize s = s
  let canonical_port port = port
end

module Http : Scheme = struct
  include Generic
  let normalize s = String.lowercase_ascii s
  let canonical_port = function Some 80 -> None | port -> port
end

let pack use_http =
  print_endline "package";
  if use_http then (module Http : Scheme) else (module Generic : Scheme)

let run use_http =
  let module Chosen = (val (pack use_http) : Scheme) in
  let name = Chosen.normalize "EXAMPLE" in
  let port = Chosen.canonical_port (Some 80) in
  match port with
  | Some value -> Printf.printf "%s %d\n" name value
  | None -> Printf.printf "%s default\n" name

let () = run true; run false
