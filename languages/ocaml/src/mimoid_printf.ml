(**************************************************************************)
(*                                                                        *)
(*                                 OCaml                                  *)
(*                                                                        *)
(*                          Benoit Vaugon, ENSTA                          *)
(*                                                                        *)
(*   Copyright 2014 Institut National de Recherche en Informatique et     *)
(*     en Automatique.                                                    *)
(*                                                                        *)
(*   All rights reserved.  This file is distributed under the terms of    *)
(*   the GNU Lesser General Public License version 2.1, with the          *)
(*   special exception on linking described in the file LICENSE.          *)
(*                                                                        *)
(**************************************************************************)

(* Changed for mimoid on 2026-12-24: taken from OCaml 5.5.2 stdlib/camlinternalFormat.ml
   (ADR 0256). [fix_padding], [fix_int_precision], [string_to_caml_string], [transform_int_alt],
   [format_caml_char] and [convert_float] are those of that file, with the string functions
   they need declared here, [escaped] is that of stdlib/bytes.ml, [char_escaped] is that of
   stdlib/char.ml, and [convert_hex] follows runtime/floats.c. The conversions of a [float] to
   decimal digits, which OCaml leaves to the C [printf], were written for mimoid.
   The OCaml frontend of mimoid compares strings and constructors by identity with [=], and
   does not read ['\\b'], so this file avoids both. *)

external string_length : string -> int = "%string_length"
external string_get : string -> int -> char = "%string_unsafe_get"
external bytes_create : int -> bytes = "caml_create_bytes"
external bytes_set : bytes -> int -> char -> unit = "%bytes_unsafe_set"
external bytes_fill : bytes -> int -> int -> char -> unit = "caml_fill_bytes" [@@noalloc]
external string_blit : string -> int -> bytes -> int -> int -> unit
  = "caml_blit_string" [@@noalloc]
external unsafe_to_string : bytes -> string = "%bytes_to_string"
external char_code : char -> int = "%identity"
external unsafe_chr : int -> char = "%identity"
external array_make : int -> 'a -> 'a array = "caml_array_make"
external array_get : 'a array -> int -> 'a = "%array_unsafe_get"
external array_set : 'a array -> int -> 'a -> unit = "%array_unsafe_set"
external format_int : string -> int -> string = "caml_format_int"
external bits_of_float : float -> int64 = "caml_int64_bits_of_float"
external int64_shift_right : int64 -> int -> int64 = "%int64_lsr"
external int64_to_int : int64 -> int = "%int64_to_int"

type padty = Left | Right | Zeros

let bytes_make n c =
  let b = bytes_create n in
  bytes_fill b 0 n c;
  b

let string_make n c = unsafe_to_string (bytes_make n c)

let string_sub s ofs len =
  let b = bytes_create len in
  string_blit s ofs b 0 len;
  unsafe_to_string b

(* Add padding spaces around a string. *)
let fix_padding padty width str =
  let len = string_length str in
  let width, padty =
    abs width,
    (* while literal padding widths are always non-negative,
       dynamically-set widths (Arg_padding, eg. %*d) may be negative;
       we interpret those as specifying a padding-to-the-left; this
       means that '0' may get dropped even if it was explicitly set,
       but:
       - this is what the legacy implementation does, and
         we preserve compatibility if possible
       - we could only signal this issue by failing at runtime,
         which is not very nice... *)
    if width < 0 then Left else padty in
  if width <= len then str else
    let res = bytes_make width (match padty with Zeros -> '0' | Left | Right -> ' ') in
    begin match padty with
    | Left  -> string_blit str 0 res 0 len
    | Right -> string_blit str 0 res (width - len) len
    | Zeros when len > 0 && (str.[0] = '+' || str.[0] = '-' || str.[0] = ' ') ->
      bytes_set res 0 str.[0];
      string_blit str 1 res (width - len + 1) (len - 1)
    | Zeros when len > 1 && str.[0] = '0' && (str.[1] = 'x' || str.[1] = 'X') ->
      bytes_set res 1 str.[1];
      string_blit str 2 res (width - len + 2) (len - 2)
    | Zeros ->
      string_blit str 0 res (width - len) len
    end;
    unsafe_to_string res

(* Add '0' padding to int, int32, nativeint or int64 string representation. *)
let fix_int_precision prec str =
  let prec = abs prec in
  let len = string_length str in
  match str.[0] with
  | ('+' | '-' | ' ') as c when prec + 1 > len ->
    let res = bytes_make (prec + 1) '0' in
    bytes_set res 0 c;
    string_blit str 1 res (prec - len + 2) (len - 1);
    unsafe_to_string res
  | '0' when prec + 2 > len && len > 1 && (str.[1] = 'x' || str.[1] = 'X') ->
    let res = bytes_make (prec + 2) '0' in
    bytes_set res 1 str.[1];
    string_blit str 2 res (prec - len + 4) (len - 2);
    unsafe_to_string res
  | '0' .. '9' | 'a' .. 'f' | 'A' .. 'F' when prec > len ->
    let res = bytes_make prec '0' in
    string_blit str 0 res (prec - len) len;
    unsafe_to_string res
  | _ ->
    str

let char_string c = string_make 1 c

(* The flags are those of the conversion, so the compiler names the side. *)
let pad_left width str = fix_padding Left width str
let pad_right width str = fix_padding Right width str
let pad_zeros width str = fix_padding Zeros width str

let escaped s =
  let len = string_length s in
  let n = ref 0 in
  for i = 0 to len - 1 do
    n := !n +
      (match string_get s i with
       | '\"' | '\\' | '\n' | '\t' | '\r' | '\x08' -> 2
       | ' ' .. '~' -> 1
       | _ -> 4)
  done;
  if !n = len then s
  else begin
    let res = bytes_create !n in
    let pos = ref 0 in
    let put c = bytes_set res !pos c; pos := !pos + 1 in
    for i = 0 to len - 1 do
      match string_get s i with
      | ('\"' | '\\') as c -> put '\\'; put c
      | '\n' -> put '\\'; put 'n'
      | '\t' -> put '\\'; put 't'
      | '\r' -> put '\\'; put 'r'
      | '\x08' -> put '\\'; put 'b'
      | (' ' .. '~') as c -> put c
      | c ->
        let a = char_code c in
        put '\\';
        put (unsafe_chr (48 + a / 100));
        put (unsafe_chr (48 + (a / 10) mod 10));
        put (unsafe_chr (48 + a mod 10))
    done;
    unsafe_to_string res
  end

(* Escape a string according to the OCaml lexing convention. *)
let string_to_caml_string str =
  let str = escaped str in
  let l = string_length str in
  let res = bytes_make (l + 2) '"' in
  string_blit str 0 res 1 l;
  unsafe_to_string res

let char_escaped c =
  match c with
  | '\'' -> "\\'"
  | '"' -> "\""
  | c -> escaped (string_make 1 c)

(* Convert a char to a string according to the OCaml lexical convention. *)
let format_caml_char c =
  let str = char_escaped c in
  let l = string_length str in
  let res = bytes_make (l + 2) '\'' in
  string_blit str 0 res 1 l;
  unsafe_to_string res

(* [%#d], [%#i] and [%#u]: a '_' between each three digits. *)
let transform_int_alt s =
  let digits =
    let n = ref 0 in
    for i = 0 to string_length s - 1 do
      match string_get s i with
      | '0'..'9' -> n := !n + 1
      | _ -> ()
    done;
    !n
  in
  let buf = bytes_create (string_length s + (digits - 1) / 3) in
  let pos = ref 0 in
  let put c = bytes_set buf !pos c; pos := !pos + 1 in
  let left = ref ((digits - 1) mod 3 + 1) in
  for i = 0 to string_length s - 1 do
    match string_get s i with
    | '0'..'9' as c ->
        if !left = 0 then (put '_'; left := 3);
        left := !left - 1;
        put c
    | c -> put c
  done;
  unsafe_to_string buf

(* Convert an integer to a string. [symb] is one of "duxXo", [sign] is what goes before a
   number that is not negative: '+', ' ' or '-' for nothing. *)
let convert_int symb sign alt n =
  match symb with
  | 'd' ->
    let str = format_int "%d" n in
    let str = if alt then transform_int_alt str else str in
    if n < 0 || sign = '-' then str else string_make 1 sign ^ str
  | 'u' ->
    let str = format_int "%u" n in
    if alt then transform_int_alt str else str
  | 'x' ->
    let str = format_int "%x" n in
    if alt && n <> 0 then "0x" ^ str else str
  | 'X' ->
    let str = format_int "%X" n in
    if alt && n <> 0 then "0X" ^ str else str
  | _ ->
    let str = format_int "%o" n in
    if alt && n <> 0 then "0" ^ str else str

(* The same for the 32 bits of an [int32]. *)
let convert_int32 symb sign alt n =
  convert_int symb sign alt (if symb = 'd' then n else n land 0xffffffff)

(******************************************************************************)
(* Decimal digits of a [float] *)

let limb = 1_000_000_000

(* Multiply the number in the first [len] limbs of [a], the lowest first, by [f]. *)
let rec multiply a len f i carry =
  if i < len then begin
    let v = array_get a i * f + carry in
    array_set a i (v mod limb);
    multiply a len f (i + 1) (v / limb)
  end else if carry > 0 then begin
    array_set a len carry;
    len + 1
  end else len

let rec multiply_power a len f step n =
  if n <= 0 then len
  else if n >= step then
    multiply_power a (multiply a len (int_of_power f step) 0 0) f step (n - step)
  else multiply a len (int_of_power f n) 0 0

and int_of_power f n = if n = 0 then 1 else f * int_of_power f (n - 1)

let rec limbs_to_string a i acc =
  if i < 0 then acc
  else
    let s = format_int "%d" (array_get a i) in
    limbs_to_string a (i - 1) (acc ^ string_make (9 - string_length s) '0' ^ s)

(* [m * 2 ^ e] as [(digits, k)]: the exact value is [digits / 10 ^ k], with [k >= 0]. *)
let rec exact_decimal m e =
  if m = 0 then ("0", 0)
  else if e < 0 && m land 1 = 0 then exact_decimal (m lsr 1) (e + 1)
  else begin
    (* The largest number is [2 ^ 53 * 5 ^ 1074], which has 767 digits. *)
    let a = array_make 90 0 in
    array_set a 0 (m mod limb);
    array_set a 1 (m / limb);
    let len = if m < limb then 1 else 2 in
    let len =
      if e >= 0 then multiply_power a len 2 29 e else multiply_power a len 5 12 (- e) in
    let top = format_int "%d" (array_get a (len - 1)) in
    (limbs_to_string a (len - 2) top, if e < 0 then - e else 0)
  end

let rec zeros_from s i =
  i >= string_length s || (string_get s i = '0' && zeros_from s (i + 1))

(* The first [n] digits of [s], which has more, rounded to the nearest, or to the even one.
   The result has [n + 1] digits if the first ones were all '9'. *)
let round_digits s n =
  let next = string_get s n in
  let up =
    next > '5'
    || (next = '5'
        && (not (zeros_from s (n + 1))
            || (n > 0 && char_code (string_get s (n - 1)) land 1 = 1))) in
  let kept = string_sub s 0 n in
  if not up then kept
  else begin
    let res = bytes_make n '0' in
    let rec carry i =
      if i < 0 then "1" ^ unsafe_to_string res
      else if string_get kept i = '9' then carry (i - 1)
      else begin
        string_blit kept 0 res 0 i;
        bytes_set res i (unsafe_chr (char_code (string_get kept i) + 1));
        unsafe_to_string res
      end in
    carry (n - 1)
  end

(* The digits of [%.<prec>f]. *)
let fixed_digits m e prec =
  let (s, k) = exact_decimal m e in
  let s =
    if prec >= k then s ^ string_make (prec - k) '0'
    else
      let keep = string_length s - (k - prec) in
      if keep < 0 then "" else round_digits s keep in
  let len = string_length s in
  let s = if len <= prec then string_make (prec + 1 - len) '0' ^ s else s in
  if prec = 0 then s
  else
    let whole = string_length s - prec in
    string_sub s 0 whole ^ "." ^ string_sub s whole prec

(* The first [n] digits of the number, and the power of ten of the first one. *)
let significant_digits m e n =
  if m = 0 then (string_make n '0', 0)
  else
    let (s, k) = exact_decimal m e in
    let len = string_length s in
    let x = len - 1 - k in
    if len <= n then (s ^ string_make (n - len) '0', x)
    else
      let r = round_digits s n in
      if string_length r > n then (string_sub r 0 n, x + 1) else (r, x)

let with_exponent s x =
  let len = string_length s in
  let frac = if len = 1 then "" else "." ^ string_sub s 1 (len - 1) in
  let abs_x = format_int "%d" (abs x) in
  string_sub s 0 1 ^ frac
  ^ (if x < 0 then "e-" else "e+")
  ^ (if string_length abs_x = 1 then "0" else "") ^ abs_x

let rec without_zeros s least =
  let len = string_length s in
  if len > least && string_get s (len - 1) = '0'
  then without_zeros (string_sub s 0 (len - 1)) least
  else s

(* The digits of [%.<prec>g]. *)
let general_digits m e prec =
  let prec = if prec = 0 then 1 else prec in
  let (s, x) = significant_digits m e prec in
  if x < - 4 || x >= prec then with_exponent (without_zeros s 1) x
  else if x < 0 then "0." ^ string_make (- x - 1) '0' ^ without_zeros s 1
  else
    let s = without_zeros s (x + 1) in
    let len = string_length s in
    if len = x + 1 then s
    else string_sub s 0 (x + 1) ^ "." ^ string_sub s (x + 1) (len - x - 1)

(******************************************************************************)

let uppercase s =
  let len = string_length s in
  let res = bytes_create len in
  for i = 0 to len - 1 do
    let c = string_get s i in
    bytes_set res i
      (if c >= 'a' && c <= 'z' then unsafe_chr (char_code c - 32) else c)
  done;
  unsafe_to_string res

(* The mantissa [m] and the exponent [e] of a finite number [m * 2 ^ e]. *)
let exponent_bits x = int64_to_int (int64_shift_right (bits_of_float x) 52) land 0x7ff
let fraction_bits x = int64_to_int (bits_of_float x) land 0xfffffffffffff
let is_negative x = int64_to_int (int64_shift_right (bits_of_float x) 63) = 1

let sign_string sign x =
  if is_negative x then "-" else if sign = '-' then "" else string_make 1 sign

(* The C [printf] conversions "feEgG", without a width. The sign of a NaN is not written. *)
let convert_decimal symb sign prec x =
  let exp = exponent_bits x in
  let frac = fraction_bits x in
  if exp = 0x7ff then
    let str = if frac = 0 then sign_string sign x ^ "inf" else "nan" in
    if symb = 'E' || symb = 'G' then uppercase str else str
  else begin
    let m = if exp = 0 then frac else frac lor 0x10000000000000 in
    let e = if exp = 0 then - 1074 else exp - 1075 in
    let str =
      match symb with
      | 'f' -> fixed_digits m e prec
      | 'e' | 'E' ->
        let (s, x) = significant_digits m e (prec + 1) in
        with_exponent s x
      | _ -> general_digits m e prec in
    sign_string sign x ^ (if symb = 'E' || symb = 'G' then uppercase str else str)
  end

(* [caml_hexstring_of_float]: a negative [prec] stands for all the digits that are needed. *)
let convert_hex x prec sign =
  let exp = exponent_bits x in
  let frac = fraction_bits x in
  let sign = sign_string sign x in
  if exp = 0x7ff then sign ^ (if frac = 0 then "infinity" else "nan")
  else begin
    let m = if exp = 0 then frac else frac lor 0x10000000000000 in
    let exp = if exp = 0 then (if frac = 0 then 0 else - 1022) else exp - 1023 in
    let m =
      if prec >= 0 && prec < 13 then begin
        let unit = 1 lsl (52 - prec * 4) in
        let half = unit lsr 1 in
        let rest = m land (unit - 1) in
        let m = m - rest in
        if rest > half || (rest = half && m land unit <> 0) then m + unit else m
      end else m in
    let digits = format_int "%x" (m land 0xfffffffffffff) in
    let digits = string_make (13 - string_length digits) '0' ^ digits in
    let digits =
      if prec < 0 then without_zeros digits 0
      else if prec < 13 then string_sub digits 0 prec
      else digits ^ string_make (prec - 13) '0' in
    sign ^ "0x" ^ format_int "%x" (m lsr 52)
    ^ (if string_length digits = 0 then "" else "." ^ digits)
    ^ (if exp < 0 then "p" else "p+") ^ format_int "%d" exp
  end

(* Convert a float to string. *)
(* Fix special case of "OCaml float format". [symb] is one of "feEgGFhH", or 'C' for [%#F]. *)
let convert_float symb sign prec x =
  let hex () = convert_hex x prec sign in
  let add_dot_if_needed str =
    let len = string_length str in
    let rec is_valid i =
      if i = len then false else
        match string_get str i with
        | '.' | 'e' | 'E' -> true
        | _ -> is_valid (i + 1) in
    if is_valid 0 then str else str ^ "." in
  let caml_special_val str =
    if exponent_bits x <> 0x7ff then str
    else if fraction_bits x <> 0 then "nan"
    else if is_negative x then "neg_infinity"
    else "infinity" in
  match symb with
  | 'h' -> hex ()
  | 'H' -> uppercase (hex ())
  | 'C' -> caml_special_val (hex ())
  | 'F' ->
    let str = convert_decimal 'g' sign (abs prec) x in
    caml_special_val (add_dot_if_needed str)
  | _ -> convert_decimal symb sign (abs prec) x

(* [caml_format_float]: a format of the C [printf] with the flags "-0+ ", a width and a
   precision. *)
let format_float fmt x =
  let len = string_length fmt in
  let bad () = invalid_arg "format_float" in
  let at i = if i < len then string_get fmt i else bad () in
  let rec number i n =
    match at i with
    | '0'..'9' as c -> number (i + 1) (n * 10 + char_code c - 48)
    | _ -> (i, n) in
  let rec flags i left zero sign =
    match at i with
    | '-' -> flags (i + 1) true zero sign
    | '0' -> flags (i + 1) left true sign
    | '+' -> flags (i + 1) left zero '+'
    | ' ' -> flags (i + 1) left zero (if sign = '+' then '+' else ' ')
    | _ -> rest i left zero sign
  and rest i left zero sign =
    let (i, width) = number i 0 in
    let (i, prec) = if at i = '.' then number (i + 1) 0 else (i, 6) in
    match at i with
    | ('f' | 'e' | 'E' | 'g' | 'G') as symb when i = len - 1 ->
      let str = convert_decimal symb sign prec x in
      if left then pad_left width str
      else if zero && exponent_bits x <> 0x7ff then pad_zeros width str
      else pad_right width str
    | _ -> bad () in
  if at 0 = '%' then flags 1 false false '-' else bad ()
