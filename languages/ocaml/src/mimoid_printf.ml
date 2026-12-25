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
   stdlib/char.ml, and [convert_hex] follows runtime/floats.c. Changed on 2026-12-25: [read_int]
   follows runtime/ints.c, and [read_float] and [read_hex] follow runtime/floats.c (ADR 0312). The conversions of a [float] to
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
(* The conversions of an integer of 64 bits. An [int] goes through [unsigned_int] first. *)
external format_int : string -> int -> string = "caml_int64_format"
external unsigned_int : int -> int = "%mimoid_unsigned_int"
external bits_of_float : float -> int64 = "caml_int64_bits_of_float"
external int64_shift_right : int64 -> int -> int64 = "%int64_lsr"
external int64_to_int : int64 -> int = "%int64_to_int"
external int64_of_int : int -> int64 = "%int64_of_int"
external int64_neg : int64 -> int64 = "%int64_neg"
external int64_add : int64 -> int64 -> int64 = "%int64_add"
external int64_mul : int64 -> int64 -> int64 = "%int64_mul"
external int64_shift_left : int64 -> int -> int64 = "%int64_lsl"
external int64_compare : int64 -> int64 -> int = "caml_int_compare"
external float_of_bits : int64 -> float = "caml_int64_float_of_bits"
external float_of_integer : int -> float = "%floatofint"
external float_mul : float -> float -> float = "%mulfloat"
external float_neg : float -> float = "%negfloat"
(* The number that the string writes, digits with a point or an exponent. *)
external read_decimal : string -> float = "%mimoid_read_decimal"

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

(* Convert an integer of 64 bits to a string. [symb] is one of "duxXo", [sign] is what goes before a
   number that is not negative: '+', ' ' or '-' for nothing. *)
let convert_int64 symb sign alt n =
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

(* The same for the 63 bits of an [int]. *)
let convert_int symb sign alt n =
  convert_int64 symb sign alt (if symb = 'd' then n else unsigned_int n)

(* The same for the 32 bits of an [int32]. *)
let convert_int32 symb sign alt n =
  convert_int64 symb sign alt (if symb = 'd' then n else n land 0xffffffff)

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

(******************************************************************************)
(* The numbers that strings write *)

(* The character at [i], or one that no number has. *)
let char_at s i = if i < string_length s then string_get s i else '?'

let digit_value c =
  match c with
  | '0'..'9' -> char_code c - 48
  | 'a'..'f' -> char_code c - 87
  | 'A'..'F' -> char_code c - 55
  | _ -> 99

(* [x > y] for the 64 bits without a sign. *)
let is_above x y =
  let flip n = int64_add n 0x8000_0000_0000_0000L in
  int64_compare (flip x) (flip y) > 0

(* The integer of [bits] bits, whose bits above them are those of the number without a sign
   where the string has a prefix, or [Failure name]. *)
let read_int s bits name =
  let fail () = raise (Failure name) in
  let len = string_length s in
  let negative = char_at s 0 = '-' in
  let start = if negative || char_at s 0 = '+' then 1 else 0 in
  let prefix = if char_at s start = '0' then char_at s (start + 1) else '?' in
  let base =
    match prefix with
    | 'x' | 'X' -> 16
    | 'o' | 'O' -> 8
    | 'b' | 'B' -> 2
    | _ -> 10 in
  let has_prefix = base <> 10 || prefix = 'u' || prefix = 'U' in
  let start = if has_prefix then start + 2 else start in
  (* The largest number that has room for one more digit. *)
  let largest =
    match base with
    | 16 -> 0x0fff_ffff_ffff_ffffL
    | 8 -> 0x1fff_ffff_ffff_ffffL
    | 2 -> 0x7fff_ffff_ffff_ffffL
    | _ -> 0x1999_9999_9999_9999L in
  let rec go i n =
    if i >= len then n
    else
      let c = string_get s i in
      if c = '_' then go (i + 1) n
      else begin
        let d = digit_value c in
        if d >= base || is_above n largest then fail ()
        else begin
          let digit = int64_of_int d in
          let next = int64_add (int64_mul n (int64_of_int base)) digit in
          if is_above digit next then fail () else go (i + 1) next
        end
      end in
  if digit_value (char_at s start) >= base then fail ()
  else begin
    let n = go start 0L in
    let half = int64_shift_left 1L (bits - 1) in
    let last =
      if has_prefix then int64_add (int64_add half half) (-1L)
      else if negative then half
      else int64_add half (-1L) in
    if is_above n last then fail ()
    else if negative then int64_neg n
    else n
  end

let without_underscores s =
  let len = string_length s in
  let res = bytes_create len in
  let n = ref 0 in
  for i = 0 to len - 1 do
    let c = string_get s i in
    if c <> '_' then begin
      bytes_set res !n c;
      n := !n + 1
    end
  done;
  string_sub (unsafe_to_string res) 0 !n

let float_failure () = raise (Failure "float_of_string")

(* [2 ^ n] for a normal number *)
let power_of_two n = float_of_bits (int64_shift_left (int64_of_int (n + 1023)) 52)

(* [x * 2 ^ e], rounded once, for [x] that is [0] or from [1] to [2 ^ 60] *)
let rec scaled x e =
  if e > 1023 then scaled_up (float_mul x (power_of_two 1023)) (e - 1023)
  else if e >= -1022 then float_mul x (power_of_two e)
  else if e < -1982 then float_mul x 0.0
  else float_mul (float_mul x (power_of_two (-960))) (power_of_two (e + 960))

and scaled_up x e = float_mul x (power_of_two (if e > 1023 then 1023 else e))

(* The digits of an exponent from [i] to the end of [s]. A large one stays large. *)
let read_exponent s i =
  let len = string_length s in
  let negative = char_at s i = '-' in
  let i = if negative || char_at s i = '+' then i + 1 else i in
  let rec go i n =
    if i >= len then n
    else begin
      let d = digit_value (string_get s i) in
      if d > 9 then float_failure ()
      else go (i + 1) (if n > 100_000_000 then n else n * 10 + d)
    end in
  if i >= len then float_failure ()
  else begin
    let n = go i 0 in
    if negative then - n else n
  end

(* A hexadecimal number from [i] to the end of [s]: the first 15 digits, whose last bit is set
   when a digit after them is not zero, go to the nearest number. [point] is the number of the
   digits before the point, or [-1]. *)
let read_hex s i =
  let len = string_length s in
  let rec go i digits kept m dropped point =
    let c = if i < len then string_get s i else 'p' in
    if c = '.' then
      if point >= 0 then float_failure () else go (i + 1) digits kept m dropped digits
    else if c = 'p' || c = 'P' then begin
      let e = if i < len then read_exponent s (i + 1) else 0 in
      let e = if point >= 0 then e - 4 * (digits - point) else e in
      if digits = 0 then float_failure () else scaled (float_of_integer m) (e + 4 * dropped)
    end else begin
      let d = digit_value c in
      if d > 15 then float_failure ()
      else if m = 0 && d = 0 then go (i + 1) (digits + 1) kept m dropped point
      else if kept < 15 then go (i + 1) (digits + 1) (kept + 1) (m * 16 + d) dropped point
      else go (i + 1) (digits + 1) kept (if d = 0 then m else m lor 1) (dropped + 1) point
    end in
  go i 0 0 0 0 (-1)

(* A decimal number from [i] to the end of [s] *)
let read_plain s i =
  let len = string_length s in
  let rec skip i = if digit_value (char_at s i) <= 9 then skip (i + 1) else i in
  let whole = skip i in
  let last = if char_at s whole = '.' then skip (whole + 1) else whole in
  let digits = last - i - (if last > whole then 1 else 0) in
  if digits = 0 then float_failure ()
  else if last = len then read_decimal (string_sub s i (len - i) ^ "e0")
  else
    match string_get s last with
    | 'e' | 'E' ->
      let e = read_exponent s (last + 1) in
      read_decimal (string_sub s i (last - i) ^ "e" ^ format_int "%d" e)
    | _ -> float_failure ()

let lower_case s i =
  let len = string_length s - i in
  let res = bytes_create len in
  for k = 0 to len - 1 do
    let c = string_get s (i + k) in
    bytes_set res k
      (match c with 'A'..'Z' -> unsafe_chr (char_code c + 32) | _ -> c)
  done;
  unsafe_to_string res

let read_float s =
  let s = without_underscores s in
  let rec skip i =
    match char_at s i with
    | ' ' | '\t' | '\n' | '\011' | '\012' | '\r' -> skip (i + 1)
    | _ -> i in
  let i = skip 0 in
  let negative = char_at s i = '-' in
  let i = if negative || char_at s i = '+' then i + 1 else i in
  let x =
    match lower_case s i with
    | "nan" -> float_of_bits 0x7ff8_0000_0000_0000L
    | "inf" | "infinity" -> float_of_bits 0x7ff0_0000_0000_0000L
    | _ ->
      if char_at s i = '0' && (char_at s (i + 1) = 'x' || char_at s (i + 1) = 'X')
      then read_hex s (i + 2)
      else read_plain s i in
  if negative then float_neg x else x
