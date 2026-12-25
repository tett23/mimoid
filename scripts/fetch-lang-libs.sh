#!/bin/sh
# Fetch and cache external language standard libraries (Koka, OCaml, Emet) without committing them (ADR 0087, ADR 0112).
set -eu

KOKA_REPO="koka-lang/koka"
KOKA_REV="6ae33558b7e2d92d7f2799b02a5c0f6daa84f616"

OCAML_REPO="ocaml/ocaml"
OCAML_REV="c7b6787eb4c2b4a89e2c190e7ffdfa25082d1a6d"

EMET_REPO="tett23/emet"
EMET_REV="8df6521ce41642405f58c0b283e2ea4774ae4651"

# Only the tests read the library of Idris 2 (ADR 0323), so a build does not fetch it.
IDRIS2_REPO="idris-lang/Idris2"
IDRIS2_REV="cecc1d5d9dfda1c976385da7a61c38da631f7b18"

script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
repo_root=$(CDPATH='' cd -- "$script_dir/.." && pwd)

fetch_commit_tree() {
  repo="$1"
  rev="$2"
  dest="$3"
  shift 3

  ghq_repo=""
  if command -v ghq >/dev/null 2>&1; then
    ghq_repo=$(ghq list --full-path "github.com/$repo" 2>/dev/null | head -n 1 || true)
  fi

  if [ -n "$ghq_repo" ] && git -C "$ghq_repo" cat-file -e "${rev}^{commit}" 2>/dev/null; then
    git -C "$ghq_repo" archive "$rev" -- "$@" | tar -x -C "$dest"
    return 0
  fi

  tmp_git="$dest/.git-fetch"
  git init -q "$tmp_git"
  git -C "$tmp_git" fetch --depth 1 "https://github.com/$repo.git" "$rev"
  git -C "$tmp_git" archive FETCH_HEAD -- "$@" | tar -x -C "$dest"
  rm -rf "$tmp_git"
}

fetch_koka() {
  lib_dir="$repo_root/languages/koka/lib"
  stamp="$lib_dir/.fetched-rev"
  if [ -f "$stamp" ] && [ "$(cat "$stamp")" = "$KOKA_REV" ] && [ -f "$lib_dir/std/core.kk" ] && [ -f "$lib_dir/LICENSE" ]; then
    echo "koka stdlib $KOKA_REV already present at $lib_dir"
    return 0
  fi

  work=$(mktemp -d "${TMPDIR:-/tmp}/fetch-koka-lib.XXXXXX")
  trap 'rm -rf "$work"' EXIT
  mkdir -p "$work/src" "$lib_dir"

  fetch_commit_tree "$KOKA_REPO" "$KOKA_REV" "$work/src" \
    LICENSE \
    lib/std/core.kk \
    lib/std/core \
    lib/std/data \
    lib/std/num \
    lib/std/os \
    lib/std/text/parse.kk \
    lib/std/time.kk \
    lib/std/time

  rm -rf "$lib_dir/std" "$lib_dir/LICENSE" "$stamp"
  cp "$work/src/LICENSE" "$lib_dir/LICENSE"
  mkdir -p "$lib_dir/std"
  cp -R "$work/src/lib/std/"* "$lib_dir/std/"
  rm -f "$lib_dir/std/time/timezone.kk" "$lib_dir/std/time/ut1.kk"
  printf '%s\n' "$KOKA_REV" > "$stamp"

  rm -rf "$work"
  trap - EXIT
  echo "Fetched koka stdlib ($KOKA_REV) into $lib_dir"
}

write_ocaml_sys_ml() {
  out="$1"
  cat <<'EOF' > "$out"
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

(* Changed for mimoid on 2026-12-16: generated from OCaml 5.5.2 stdlib/sys.ml.in, with fixed
   constants for the target and without the C primitives (ADR 0081). Changed on 2026-12-24:
   the limits of the lengths are those of a 64-bit OCaml (ADR 0258). Changed on 2026-12-25:
   an [int] has 63 bits (ADR 0312). *)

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
let int_size = 63
let max_string_length = (1 lsl 57) - 9
let max_array_length = (1 lsl 54) - 1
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
EOF
}

fetch_ocaml() {
  lib_dir="$repo_root/languages/ocaml/lib"
  stamp="$lib_dir/.fetched-rev"
  if [ -f "$stamp" ] && [ "$(cat "$stamp")" = "$OCAML_REV" ] && [ -f "$lib_dir/stdlib/stdlib.ml" ] && [ -f "$lib_dir/stdlib/sys.ml" ] && [ -f "$lib_dir/stdlib/sys.mli" ] && [ -f "$lib_dir/LICENSE" ]; then
    # sys.ml comes from this script, not from the commit, so an older one is replaced.
    work=$(mktemp -d "${TMPDIR:-/tmp}/fetch-ocaml-lib.XXXXXX")
    trap 'rm -rf "$work"' EXIT
    write_ocaml_sys_ml "$work/sys.ml"
    cmp -s "$work/sys.ml" "$lib_dir/stdlib/sys.ml" || cp "$work/sys.ml" "$lib_dir/stdlib/sys.ml"
    rm -rf "$work"
    trap - EXIT
    echo "ocaml stdlib $OCAML_REV already present at $lib_dir"
    return 0
  fi

  work=$(mktemp -d "${TMPDIR:-/tmp}/fetch-ocaml-lib.XXXXXX")
  trap 'rm -rf "$work"' EXIT
  mkdir -p "$work/src" "$lib_dir"

  ocaml_files="
    stdlib/arg.ml stdlib/array.ml stdlib/arrayLabels.ml stdlib/atomic.ml
    stdlib/bigarray.ml stdlib/bool.ml stdlib/buffer.ml stdlib/bytes.ml
    stdlib/bytesLabels.ml stdlib/callback.ml stdlib/camlinternalFormatBasics.ml
    stdlib/camlinternalLazy.ml stdlib/char.ml stdlib/complex.ml stdlib/condition.ml
    stdlib/digest.ml stdlib/domain.ml stdlib/either.ml stdlib/ephemeron.ml
    stdlib/filename.ml stdlib/float.ml stdlib/fun.ml stdlib/gc.ml
    stdlib/hashtbl.ml stdlib/iarray.ml stdlib/in_channel.ml stdlib/int.ml
    stdlib/int32.ml stdlib/int64.ml stdlib/lazy.ml stdlib/lexing.ml
    stdlib/list.ml stdlib/listLabels.ml stdlib/map.ml stdlib/marshal.ml
    stdlib/moreLabels.ml stdlib/mutex.ml stdlib/nativeint.ml stdlib/obj.ml
    stdlib/option.ml stdlib/out_channel.ml stdlib/pair.ml stdlib/parsing.ml
    stdlib/printexc.ml stdlib/queue.ml stdlib/random.ml stdlib/repr.ml
    stdlib/result.ml stdlib/seq.ml stdlib/set.ml stdlib/stack.ml
    stdlib/stdLabels.ml stdlib/stdlib.ml stdlib/string.ml stdlib/stringLabels.ml
    stdlib/type.ml stdlib/uchar.ml stdlib/unit.ml stdlib/weak.ml
  "

  # The .mli of each module, for the labels of its functions (ADR 0314).
  ocaml_interfaces="stdlib/sys.mli"
  for f in $ocaml_files; do
    ocaml_interfaces="$ocaml_interfaces ${f}i"
  done

  fetch_commit_tree "$OCAML_REPO" "$OCAML_REV" "$work/src" LICENSE $ocaml_files $ocaml_interfaces

  rm -rf "$lib_dir/stdlib" "$lib_dir/LICENSE" "$stamp"
  cp "$work/src/LICENSE" "$lib_dir/LICENSE"
  mkdir -p "$lib_dir/stdlib"
  cp "$work/src/stdlib/"*.ml "$work/src/stdlib/"*.mli "$lib_dir/stdlib/"
  write_ocaml_sys_ml "$lib_dir/stdlib/sys.ml"
  printf '%s\n' "$OCAML_REV" > "$stamp"

  rm -rf "$work"
  trap - EXIT
  echo "Fetched ocaml stdlib ($OCAML_REV) into $lib_dir"
}

fetch_emet() {
  lib_dir="$repo_root/languages/emet/lib"
  stamp="$lib_dir/.fetched-rev"
  if [ -f "$stamp" ] && [ "$(cat "$stamp")" = "$EMET_REV" ] && [ -d "$lib_dir/stdlib" ] && [ -f "$lib_dir/Cargo.toml" ] && [ -f "$lib_dir/LICENSE" ]; then
    echo "emet stdlib $EMET_REV already present at $lib_dir"
    return 0
  fi

  work=$(mktemp -d "${TMPDIR:-/tmp}/fetch-emet-lib.XXXXXX")
  trap 'rm -rf "$work"' EXIT
  mkdir -p "$work/src" "$lib_dir"

  fetch_commit_tree "$EMET_REPO" "$EMET_REV" "$work/src" \
    LICENSE \
    Cargo.toml \
    Cargo.lock \
    build.rs \
    src \
    grammar \
    stdlib

  rm -rf \
    "$lib_dir/stdlib" \
    "$lib_dir/src" \
    "$lib_dir/grammar" \
    "$lib_dir/Cargo.toml" \
    "$lib_dir/Cargo.lock" \
    "$lib_dir/build.rs" \
    "$lib_dir/LICENSE" \
    "$stamp"

  cp "$work/src/LICENSE" "$lib_dir/LICENSE"
  cp "$work/src/Cargo.toml" "$lib_dir/Cargo.toml"
  cp "$work/src/Cargo.lock" "$lib_dir/Cargo.lock"
  cp "$work/src/build.rs" "$lib_dir/build.rs"
  cp -R "$work/src/src" "$lib_dir/src"
  cp -R "$work/src/grammar" "$lib_dir/grammar"
  cp -R "$work/src/stdlib" "$lib_dir/stdlib"
  printf '%s\n' "$EMET_REV" > "$stamp"

  rm -rf "$work"
  trap - EXIT
  echo "Fetched emet stdlib ($EMET_REV) into $lib_dir"
}

fetch_idris2_std() {
  lib_dir="$repo_root/languages/idris2/.std-libs"
  stamp="$lib_dir/.fetched-rev"
  if [ -f "$stamp" ] && [ "$(cat "$stamp")" = "$IDRIS2_REV" ] && [ -d "$lib_dir/prelude" ] && [ -d "$lib_dir/base" ]; then
    echo "idris2 stdlib $IDRIS2_REV already present at $lib_dir"
    return 0
  fi

  work=$(mktemp -d "${TMPDIR:-/tmp}/fetch-idris2-lib.XXXXXX")
  trap 'rm -rf "$work"' EXIT
  mkdir -p "$work/src"

  fetch_commit_tree "$IDRIS2_REPO" "$IDRIS2_REV" "$work/src" LICENSE libs/prelude libs/base

  rm -rf "$lib_dir"
  mkdir -p "$lib_dir"
  cp "$work/src/LICENSE" "$lib_dir/LICENSE"
  cp -R "$work/src/libs/prelude" "$lib_dir/prelude"
  cp -R "$work/src/libs/base" "$lib_dir/base"
  printf '%s\n' "$IDRIS2_REV" > "$stamp"

  rm -rf "$work"
  trap - EXIT
  echo "Fetched idris2 stdlib ($IDRIS2_REV) into $lib_dir"
}

targets="koka ocaml emet"
if [ "$#" -gt 0 ]; then
  targets="$*"
fi

for target in $targets; do
  case "$target" in
    koka) fetch_koka ;;
    ocaml) fetch_ocaml ;;
    emet) fetch_emet ;;
    idris2-std) fetch_idris2_std ;;
    common|haskell|scala3|fsharp|idris2) ;;
    *)
      echo "error: unknown language target '$target'" >&2
      exit 1
      ;;
  esac
done
