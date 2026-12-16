(**************************************************************************)
(*                                                                        *)
(*                                 OCaml                                  *)
(*                                                                        *)
(*             Xavier Leroy, projet Cristal, INRIA Rocquencourt           *)
(*                                                                        *)
(*   Copyright 1996 Institut National de Recherche en Informatique et     *)
(*     en Automatique.                                                    *)
(*                                                                        *)
(*   All rights reserved.  This file is distributed under the terms of    *)
(*   the GNU Lesser General Public License version 2.1, with the          *)
(*   special exception on linking described in the file LICENSE.          *)
(*                                                                        *)
(**************************************************************************)

(* Generated for mimoid from OCaml 5.5.2 stdlib/sys.ml.in (ADR 0081). *)

let argv = [| "" |]
let executable_name = ""
let get_argv () = argv

let file_exists _ = false
let is_directory _ = raise (Sys_error "Sys.is_directory: not supported")
let is_regular_file _ = raise (Sys_error "Sys.is_regular_file: not supported")
let remove _ = raise (Sys_error "Sys.remove: not supported")
let rename _ _ = raise (Sys_error "Sys.rename: not supported")
let getenv _ = raise Not_found
let getenv_opt _ = None
let command _ = 127
let time () = 0.0
let chdir _ = raise (Sys_error "Sys.chdir: not supported")
let mkdir _ _ = raise (Sys_error "Sys.mkdir: not supported")
let rmdir _ = raise (Sys_error "Sys.rmdir: not supported")
let getcwd () = "/"
let readdir _ = raise (Sys_error "Sys.readdir: not supported")

let interactive = ref false

let os_type = "Unix"

type backend_type =
  | Native
  | Bytecode
  | Other of string

let backend_type = Native
let unix = true
let win32 = false
let cygwin = false
let big_endian = false
let word_size = 64
let int_size = 64
let max_string_length = (-1) lsr 1
let max_array_length = (-1) lsr 1
let io_buffer_size = 65536
let runtime_variant () = ""
let runtime_parameters () = ""

external opaque_identity : 'a -> 'a = "%opaque"

let enable_runtime_warnings _ = ()
let runtime_warnings_enabled () = false

let ocaml_version = "5.5.2"

type extra_prefix = Plus | Tilde
type ocaml_release_info = {
  major : int;
  minor : int;
  patchlevel : int;
  extra : (extra_prefix * string) option;
}

let ocaml_release = {
  major = 5;
  minor = 5;
  patchlevel = 2;
  extra = None;
}

exception Break

let catch_break _ = ()

type signal_behavior =
  | Signal_default
  | Signal_ignore
  | Signal_handle of (int -> unit)

let signal _ _ = Signal_default
let set_signal _ _ = ()

let sigabrt = -1
let sigalrm = -2
let sigfpe = -3
let sighup = -4
let sigill = -5
let sigint = -6
let sigkill = -7
let sigpipe = -8
let sigquit = -9
let sigsegv = -10
let sigterm = -11
let sigusr1 = -12
let sigusr2 = -13
let sigchld = -14
let sigcont = -15
let sigstop = -16
let sigtstp = -17
let sigttin = -18
let sigttou = -19
let sigvtalrm = -20
let sigprof = -21
let sigbus = -22
let sigpoll = -23
let sigsys = -24
let sigtrap = -25
let sigurg = -26
let sigxcpu = -27
let sigxfsz = -28

module Immediate64 = struct
  module type Non_immediate = sig
    type t
  end
  module type Immediate = sig
    type t
  end
  module Make (Immediate : Immediate) (Non_immediate : Non_immediate) = struct
    type t = Immediate.t
    type 'a repr =
      | Immediate : Immediate.t repr
      | Non_immediate : Non_immediate.t repr
    let repr = Immediate
  end
end
