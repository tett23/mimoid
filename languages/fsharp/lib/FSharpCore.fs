namespace global

/// The exceptions of the library. A module of the inputs with the name `Operators` replaces the
/// embedded one, so they have a module of their own.
[<AutoOpen>]
module __Errors =
    let __withNumber (msg: string) (n: int) (rest: string) =
        __mimoid_str_concat msg (__mimoid_str_concat (__mimoid_int_to_str n) rest)
    let __withParameter (msg: string) (param: string) =
        if __mimoid_str_len param = 0 then msg
        else __mimoid_str_concat msg (__mimoid_str_concat " (Parameter '" (__mimoid_str_concat param "')"))
    let __argument param msg =
        __mimoid_throw (__mimoid_exn "System.ArgumentException" (__withParameter msg param))
    let __invalidOperation msg = __mimoid_throw (__mimoid_exn "System.InvalidOperationException" msg)
    let __outOfRange param msg =
        __mimoid_throw (__mimoid_exn "System.ArgumentOutOfRangeException" (__withParameter msg param))
    /// An argument of a method of .NET, whose message ends with the value `n`.
    let __outOfRangeValue (param: string) (n: int) (rest: string) =
        let head = __mimoid_str_concat param (__withNumber " ('" n rest)
        let message = __mimoid_str_concat (__withParameter head param) (__withNumber "\nActual value was " n ".")
        __mimoid_throw (__mimoid_exn "System.ArgumentOutOfRangeException" message)
    let __outsideArray () =
        __mimoid_throw (__mimoid_exn "System.IndexOutOfRangeException" "Index was outside the bounds of the array.")
    let __overflow msg = __mimoid_throw (__mimoid_exn "System.OverflowException" msg)
    let __formatError msg = __mimoid_throw (__mimoid_exn "System.FormatException" msg)
    let __keyNotFound msg =
        __mimoid_throw (__mimoid_exn "System.Collections.Generic.KeyNotFoundException" msg)
    let __notFound () =
        __keyNotFound "An index satisfying the predicate was not found in the collection."
    let __emptyList () = __argument "list" "The input list was empty."
    let __emptyArray () = __argument "array" "The input array was empty."
    let __emptySequence param = __argument param "The input sequence was empty."
    let __checkNonNegative (param: string) (n: int) =
        if n < 0 then
            let head = __mimoid_str_concat "The input must be non-negative.\n" param
            __argument param (__mimoid_str_concat head (__withNumber " = " n ""))
    let __checkPositive (param: string) (n: int) =
        if n <= 0 then
            let head = __mimoid_str_concat "The input must be positive.\n" param
            __argument param (__mimoid_str_concat head (__withNumber " = " n ""))
    /// `n` elements, as the messages of .NET write them.
    let __elements (n: int) = __withNumber "" n (if n = 1 then " element" else " elements")
    let __beyondArray (n: int) (size: int) =
        let head = __withNumber "The index is outside the legal range.\ncount = " n ", array.Length = "
        __outOfRange "count" (__withNumber head size "")
    /// The exception for the lists `list1` and `list2`, of which `shorter` ends `n` items before
    /// `longer`.
    let __differentLengths (shorter: string) (n: int) (longer: string) =
        let head = __mimoid_str_concat "The lists had different lengths.\n" shorter
        let by = __mimoid_str_concat " is " (__mimoid_str_concat (__elements n) " shorter than ")
        __argument shorter (__mimoid_str_concat head (__mimoid_str_concat by longer))

[<AutoOpen>]
module Operators =
    type Choice<'T1, 'T2> =
        | Choice1Of2 of 'T1
        | Choice2Of2 of 'T2

    let not x = if x then false else true
    let ignore _ = ()
    let id x = x
    let fst (a, _) = a
    let snd (_, b) = b
    let defaultArg opt defVal =
        match opt with
        | Some v -> v
        | None -> defVal
    let min a b = if a < b then a else b
    let max a b = if a > b then a else b
    let box x = x
    let unbox x = x
    let invalidArg param msg = __argument param msg
    let invalidOp msg = __invalidOperation msg
    let failwith msg = __mimoid_throw (__mimoid_exn "System.Exception" msg)
    let raise exn = __mimoid_throw exn
    let using resource action =
        try action resource finally __mimoid_dispose resource
    // The functions below are called only by the lowering, where the types of the operands
    // choose them (ADR 0303).

    /// `a % b` for floating-point numbers: the remainder has the sign of `a` and is exact.
    let __remainder (a: float) (b: float) : float =
        let x: float = if a < 0.0 then -a else a
        let y: float = if b < 0.0 then -b else b
        let infinity: float = 1.0 / 0.0
        if y = 0.0 || a <> a || b <> b || x = infinity then infinity - infinity
        else if y = infinity then a
        else
            // The largest `y * 2^k` that is not larger than `r`
            let rec scale (r: float) (t: float) : float = if t + t <= r then scale r (t + t) else t
            let rec go (r: float) : float = if r < y then r else go (r - scale r y)
            let r: float = go x
            if a < 0.0 || (a = 0.0 && 1.0 / a < 0.0) then -r else r

    // The functions `__dd...` compute with the sum of two numbers, `(high, low)`.

    // The parts have a type here, since the library is lowered without inference.
    let __ddHigh (a, _) : float = a
    let __ddLow (_, b) : float = b

    let __ddSum (a: float) (b: float) =
        let s: float = a + b
        let t: float = s - a
        (s, (a - (s - t)) + (b - t))

    let __ddAdd a b =
        let ah: float = __ddHigh a
        let al: float = __ddLow a
        let bh: float = __ddHigh b
        let bl: float = __ddLow b
        let s = __ddSum ah bh
        let t = __ddSum al bl
        let sh: float = __ddHigh s
        let sl: float = __ddLow s
        let th: float = __ddHigh t
        let tl: float = __ddLow t
        let u = __ddSum sh (sl + th)
        let uh: float = __ddHigh u
        let ul: float = __ddLow u
        __ddSum uh (ul + tl)

    let __ddMultiply a b =
        let ah: float = __ddHigh a
        let al: float = __ddLow a
        let bh: float = __ddHigh b
        let bl: float = __ddLow b
        // The halves of the high parts, whose products are exact
        let ta: float = 134217729.0 * ah
        let a1: float = ta - (ta - ah)
        let a2: float = ah - a1
        let tb: float = 134217729.0 * bh
        let b1: float = tb - (tb - bh)
        let b2: float = bh - b1
        let p: float = ah * bh
        let e: float = ((a1 * b1 - p) + a1 * b2 + a2 * b1) + a2 * b2
        __ddSum p (e + (ah * bl + al * bh))

    let __ddDivide a b =
        let bh: float = __ddHigh b
        let ah: float = __ddHigh a
        let q1: float = ah / bh
        let r1 = __ddAdd a (__ddMultiply b (-q1, 0.0))
        let r1h: float = __ddHigh r1
        let q2: float = r1h / bh
        let r2 = __ddAdd r1 (__ddMultiply b (-q2, 0.0))
        let r2h: float = __ddHigh r2
        let q3: float = r2h / bh
        __ddAdd (__ddSum q1 q2) (q3, 0.0)

    /// `x * 2^k`, rounded at each step. The steps are exact unless a result is subnormal.
    let rec __scale (x: float) k : float =
        if k >= 512 then __scale (x * 1.3407807929942597e154) (k - 512)
        else if k >= 32 then __scale (x * 4294967296.0) (k - 32)
        else if k > 0 then __scale (x * 2.0) (k - 1)
        else if k <= -512 then __scale (x * 7.458340731200207e-155) (k + 512)
        else if k <= -32 then __scale (x * 2.3283064365386963e-10) (k + 32)
        else if k < 0 then __scale (x * 0.5) (k + 1)
        else x

    /// `(m, k)` with `x * 2^e = m * 2^k` and `m` from `sqrt 0.5` to `sqrt 2`, for a positive `x`
    let rec __significand (x: float) e =
        if x >= 6074001000.0 then __significand (x * 2.3283064365386963e-10) (e + 32)
        else if x >= 1.4142135623730951 then __significand (x * 0.5) (e + 1)
        else if x < 1.6e-10 then __significand (x * 4294967296.0) (e - 32)
        else if x < 0.7071067811865476 then __significand (x * 2.0) (e - 1)
        else (x, e)

    /// The number nearest to `v * 2^k`, for a positive `v` near 1
    let __ddRound v k : float =
        let vh: float = __ddHigh v
        let s = __significand vh 0
        let h: float = __ddHigh s
        let j = snd s
        let vl: float = __ddLow v
        let l: float = __scale vl (0 - j)
        let e = k + j
        let big: float = 4503599627370496.0
        if e >= -1021 then __scale h e
        else if e < -1090 then 0.0
        else
            // The multiple of the smallest positive number
            let t: float = __scale h (e + 1074)
            if t >= big then __scale h e
            else
                let u: float = __scale l (e + 1074)
                let r: float = big + t
                let n: float = r - big
                let d: float = t - n
                let m: float =
                    if d = 0.5 && u > 0.0 then n + 1.0
                    else if d = -0.5 && u < 0.0 then n - 1.0
                    else n
                m * 5e-324

    /// The logarithm of `m` from `sqrt 0.5` to `sqrt 2`: the series of `2 * artanh s`
    let __ddLog (m: float) =
        let s = __ddDivide (m - 1.0, 0.0) (__ddSum m 1.0)
        let z = __ddMultiply s s
        let rec go n sum =
            if n < 0 then sum
            else
                let d: float = float n
                go (n - 2) (__ddAdd (__ddMultiply sum z) (__ddDivide (1.0, 0.0) (d, 0.0)))
        __ddMultiply (go 45 (0.0, 0.0)) (__ddMultiply s (2.0, 0.0))

    /// `(v, k)` with `exp p = v * 2^k`
    let __ddExp p =
        let ph: float = __ddHigh p
        let q: float = ph * 1.4426950408889634
        let k = if q >= 0.0 then int (q + 0.5) else int (q - 0.5)
        let kf: float = float k
        let r = __ddAdd p (__ddMultiply (0.6931471805599453, 2.3190468138462996e-17) (-kf, 0.0))
        let t = __ddMultiply r (0.00390625, 0.0)
        let rec series n sum =
            if n = 0 then sum
            else
                let d: float = float n
                series (n - 1) (__ddAdd (1.0, 0.0) (__ddMultiply sum (__ddDivide t (d, 0.0))))
        let rec square n v = if n = 0 then v else square (n - 1) (__ddMultiply v v)
        (square 8 (series 11 (1.0, 0.0)), k)

    /// `x ** y` for a positive finite `x` other than 1 and a finite `y` other than 0
    let __positivePower (x: float) (y: float) : float =
        let s = __significand x 0
        let m: float = __ddHigh s
        let e = snd s
        let ef: float = float e
        let logm = __ddLog m
        let logh: float = __ddHigh logm
        let estimate: float = y * (ef * 0.6931471805599453 + logh)
        if estimate > 720.0 then 1.0 / 0.0
        else if estimate < -760.0 then 0.0
        else
            let a: float = if y < 0.0 then -y else y
            let n = if a <= 2000.0 then int a else 0
            let nf: float = float n
            if nf = a && (a <= 64.0 || m = 1.0) then
                // A product of the factors is exact as long as it fits in two numbers.
                let rec go b n acc =
                    if n = 0 then acc
                    else
                        let next = if n % 2 = 1 then __ddMultiply acc b else acc
                        if n = 1 then next else go (__ddMultiply b b) (n / 2) next
                let v = if m = 1.0 then (1.0, 0.0) else go (m, 0.0) n (1.0, 0.0)
                if y < 0.0 then __ddRound (__ddDivide (1.0, 0.0) v) (0 - e * n)
                else __ddRound v (e * n)
            else
                let logx = __ddAdd (__ddMultiply (ef, 0.0) (0.6931471805599453, 2.3190468138462996e-17)) logm
                let r = __ddExp (__ddMultiply (y, 0.0) logx)
                __ddRound (fst r) (snd r)

    /// `x ** y`: the number nearest to the power, with the special values of IEEE 754
    let __power (x: float) (y: float) : float =
        let infinity: float = 1.0 / 0.0
        let ax: float = if x < 0.0 then -x else x
        let ay: float = if y < 0.0 then -y else y
        // Every number from 2^53 on is an even integer.
        let small = ay < 9007199254740992.0
        let n = if small then int ay else 0
        let nf: float = float n
        let whole = not small || nf = ay
        let odd = small && nf = ay && n % 2 = 1
        let negative = x < 0.0 || (x = 0.0 && 1.0 / x < 0.0)
        if y = 0.0 || x = 1.0 then 1.0
        else if x <> x || y <> y then infinity - infinity
        else if ay = infinity then
            if ax = 1.0 then 1.0
            else if (ax > 1.0) = (y > 0.0) then infinity
            else 0.0
        else
            let r: float =
                if ax = 0.0 || ax = infinity then (if (ax = 0.0) = (y > 0.0) then 0.0 else infinity)
                else if negative && not whole then infinity - infinity
                else if ax = 1.0 then 1.0
                else __positivePower ax y
            if negative && odd then -r else r

    /// `round x`: a half goes to the even neighbor.
    let __round (x: float) : float =
        if x <> x || x >= 4503599627370496.0 || x <= -4503599627370496.0 then x
        else
            let n = int x
            let t: float = float n
            let d: float = x - t
            let odd = n % 2 <> 0
            let r: float =
                if d > 0.5 || (d = 0.5 && odd) then t + 1.0
                else if d < -0.5 || (d = -0.5 && odd) then t - 1.0
                else t
            if r = 0.0 && x < 0.0 then -0.0 else r

    /// The order of two numbers. A `nan` is unordered, unless `total` holds.
    let __compareFloats total (x: float) (y: float) =
        if x < y then -1
        else if x > y then 1
        else if x = y then 0
        else if total then (if y = y then -1 else if x = x then 1 else 0)
        else -9223372036854775808L

    /// The code point that starts at the byte `i` of a string in UTF-8.
    let __codePoint s i =
        let b = __mimoid_str_at s i
        let next k = __mimoid_str_at s (i + k) - 128
        if b < 128 then b
        else if b < 224 then (b - 192) * 64 + next 1
        else if b < 240 then ((b - 224) * 64 + next 1) * 64 + next 2
        else (((b - 240) * 64 + next 1) * 64 + next 2) * 64 + next 3

    /// The number of UTF-16 code units of the bytes of `s` from `i`.
    let rec __unitsFrom s i acc =
        if i >= __mimoid_str_len s then acc
        else
            let b = __mimoid_str_at s i
            if b < 128 then __unitsFrom s (i + 1) (acc + 1)
            else if b < 192 then __unitsFrom s (i + 1) acc
            else if b < 240 then __unitsFrom s (i + 1) (acc + 1)
            else __unitsFrom s (i + 1) (acc + 2)

    /// `String.CompareOrdinal x y`: the difference of the first UTF-16 code units that differ.
    /// When one string starts with the other, .NET 8 reads the zero that ends the shorter one if
    /// its length is zero or odd, and returns the difference of the lengths otherwise.
    let __compareStrings x y =
        let n = __mimoid_str_len x
        let m = __mimoid_str_len y
        // The first byte that differs, moved back to the start of its character
        let rec start i = if i > 0 && __mimoid_str_at x i / 64 = 2 then start (i - 1) else i
        let unit c = if c < 65536 then c else 55296 + (c - 65536) / 1024
        let rec go i =
            if i >= n && i >= m then 0
            else if i >= n || i >= m then
                let shorter = if i >= n then __unitsFrom x 0 0 else __unitsFrom y 0 0
                if shorter > 0 && shorter % 2 = 0 then __unitsFrom x i 0 - __unitsFrom y i 0
                else if i >= n then 0 - unit (__codePoint y i)
                else unit (__codePoint x i)
            else if __mimoid_str_at x i = __mimoid_str_at y i then go (i + 1)
            else
                let k = start i
                let a = __codePoint x k
                let b = __codePoint y k
                if unit a = unit b then a - b else unit a - unit b
        go 0

    /// The bytes of the white space of Unicode that starts at the byte `i` of `s`, or 0
    let __spaceAt s i =
        let n = __mimoid_str_len s
        let at k = if i + k < n then __mimoid_str_at s (i + k) else 0
        let b = at 0
        if b = 32 || (b >= 9 && b <= 13) then 1
        else if b = 194 && (at 1 = 133 || at 1 = 160) then 2
        else if b = 225 && at 1 = 154 && at 2 = 128 then 3
        else if b = 227 && at 1 = 128 && at 2 = 128 then 3
        else if b = 226 && at 1 = 129 && at 2 = 159 then 3
        else if b = 226 && at 1 = 128 then
            let c = at 2
            if (c >= 128 && c <= 138) || c = 168 || c = 169 || c = 175 then 3 else 0
        else 0

    /// `s.Trim()`
    let __trim s =
        let n = __mimoid_str_len s
        let rec first i =
            let k = if i < n then __spaceAt s i else 0
            if k = 0 then i else first (i + k)
        let rec last i =
            if i >= 1 && __spaceAt s (i - 1) = 1 then last (i - 1)
            else if i >= 2 && __spaceAt s (i - 2) = 2 then last (i - 2)
            else if i >= 3 && __spaceAt s (i - 3) = 3 then last (i - 3)
            else i
        let from = first 0
        if from >= n then "" else __mimoid_str_sub s from (last n - from)

    /// `s.Replace("_", "")`
    let __withoutUnderscores s =
        let n = __mimoid_str_len s
        let rec go i from acc =
            if i >= n then __mimoid_str_concat acc (__mimoid_str_sub s from (n - from))
            else if __mimoid_str_at s i = 95 then
                go (i + 1) (i + 1) (__mimoid_str_concat acc (__mimoid_str_sub s from (i - from)))
            else go (i + 1) from acc
        go 0 0 ""

    let __invalidFormat s =
        __formatError (__mimoid_str_concat "The input string '" (__mimoid_str_concat s "' was not in a correct format."))

    /// Whether the bytes of `s` from `i` are all zero, which .NET ignores after a number
    let rec __isEnd s i = i >= __mimoid_str_len s || (__mimoid_str_at s i = 0 && __isEnd s (i + 1))

    /// `int s` and the like for 32 bits, or 64 when `wide` holds. The value has a sign when
    /// `signed` holds. A decimal number is in the range of the type, and the other radixes give the
    /// bits of the number, which `-` negates.
    let __parseInteger s signed wide =
        let t = __withoutUnderscores (__trim s)
        let n = __mimoid_str_len t
        let outside name =
            __overflow (__mimoid_str_concat "Value was either too large or too small for " name)
        let own =
            if wide then (if signed then "an Int64." else "a UInt64.")
            else if signed then "an Int32."
            else "a UInt32."
        let negated = signed && n > 0 && __mimoid_str_at t 0 = 45
        let start = if negated then 1 else 0
        let prefix =
            if start + 1 < n && __mimoid_str_at t start = 48 then __mimoid_str_at t (start + 1) else 0
        let radix =
            if prefix = 120 || prefix = 88 then 16
            else if prefix = 111 || prefix = 79 then 8
            else if prefix = 98 || prefix = 66 then 2
            else 10
        let from = if radix = 10 then start else start + 2
        let value i =
            if i >= n then 99
            else
                let b = __mimoid_str_at t i
                if b >= 48 && b <= 57 then b - 48
                else if b >= 97 && b <= 102 then b - 87
                else if b >= 65 && b <= 70 then b - 55
                else 99
        // The number is `high * 2^32 + low`. `high` stays at a value past every range.
        let limit = 4294967296L
        let rec go i high low =
            let d = value i
            if d >= radix then (i, (high, low))
            else
                let l = low * radix + d
                let h = high * radix + l / 4294967296L
                go (i + 1) (if h >= limit then limit else h) (l % 4294967296L)
        if from >= n then __formatError "Input string was not in a correct format."
        else
            let sign = if radix = 10 && not negated then __mimoid_str_at t from else 0
            let digits =
                if sign = 43 || sign = 45 then from + 1
                else if radix < 10 && __mimoid_str_at t from = 43 then from + 1
                else from
            let read = go digits 0 0
            let last = fst read
            let high = fst (snd read)
            let low = snd (snd read)
            let bits = high * 4294967296L + low
            if radix = 10 then
                if last = digits || not (__isEnd t last) then __invalidFormat t
                else if negated || sign = 45 then
                    if not signed then (if high = 0 && low = 0 then 0 else outside own)
                    else if wide then
                        if high > 2147483648L || (high = 2147483648L && low > 0) then outside own
                        else 0 - bits
                    else if high > 0 || low > 2147483648L then outside own
                    else 0 - low
                else if wide then
                    if high >= (if signed then 2147483648L else limit) then outside own else bits
                else if high > 0 || (signed && low > 2147483647L) then outside own
                else low
            else
                let widest = "a UInt64."
                if radix = 16 then
                    let text = __mimoid_str_sub t from (n - from)
                    if last = from || not (__isEnd t last) then __invalidFormat text
                    else if high >= limit then outside (if signed && not wide then widest else own)
                    else ()
                else if __mimoid_str_at t from = 45 then
                    __argument "" "String cannot contain a minus sign if the base is not 10."
                else if last = digits then __formatError "Could not find any recognizable digits."
                else if high >= limit then outside widest
                else if last < n then
                    __formatError "Additional non-parsable characters are at the end of the string."
                else ()
                if wide then (if negated then 0 - bits else bits)
                else if high > 0 then outside "a UInt32."
                else if not signed then low
                else
                    let v = if low > 2147483647L then low - limit else low
                    // The negation of the smallest number is the number.
                    if negated && v > -2147483648L then 0 - v else v

    /// `char s`: the only UTF-16 code unit of `s`
    let __parseChar s =
        let n = __mimoid_str_len s
        let b = if n > 0 then __mimoid_str_at s 0 else 255
        let size = if b < 128 then 1 else if b < 224 then 2 else if b < 240 then 3 else 0
        if n = 0 || size <> n then __formatError "String must be exactly one character long."
        else __codePoint s 0

    /// The number that `float s` reads, with an exponent, or one of `+inf.0`, `-inf.0` and `+nan.0`
    let __floatText s =
        let t = __withoutUnderscores s
        let n = __mimoid_str_len t
        let at i = if i < n then __mimoid_str_at t i else 0
        let isDigit i = at i >= 48 && at i <= 57
        let isSpace i = at i = 32 || (at i >= 9 && at i <= 13)
        let isSign i = at i = 43 || at i = 45
        let rec spaces i = if i < n && isSpace i then spaces (i + 1) else i
        let rec digits i = if i < n && isDigit i then digits (i + 1) else i
        let start = spaces 0
        let whole = if isSign start then start + 1 else start
        let point = digits whole
        let fraction = if at point = 46 then digits (point + 1) else point
        let count = if at point = 46 then fraction - whole - 1 else fraction - whole
        let isE = at fraction = 101 || at fraction = 69
        let power = if isE && isSign (fraction + 1) then fraction + 2 else fraction + 1
        let hasExponent = isE && isDigit power
        let last = if hasExponent then digits power else fraction
        let is a b c =
            let word = __trim t
            let from = if __mimoid_str_len word > 0 && (__mimoid_str_at word 0 = 43 || __mimoid_str_at word 0 = 45) then 1 else 0
            let k = __mimoid_str_len a
            let rec go i =
                if i >= k then true
                else
                    let x = __mimoid_str_at word (from + i)
                    let y = __mimoid_str_at a i
                    (x = y || (x >= 65 && x <= 90 && x + 32 = y)) && go (i + 1)
            if __mimoid_str_len word = from + k && go 0 then
                (if from = 1 && __mimoid_str_at word 0 = 45 then b else c)
            else ""
        if count > 0 && __isEnd t (spaces last) then
            let number = __mimoid_str_sub t start (last - start)
            if hasExponent then number else __mimoid_str_concat number "e0"
        else
            let infinite = is "infinity" "-inf.0" "+inf.0"
            let nan = is "nan" "+nan.0" "+nan.0"
            if __mimoid_str_len infinite > 0 then infinite
            else if __mimoid_str_len nan > 0 then nan
            else __invalidFormat t

    /// `arr.[i]`
    let __arrayItem arr i =
        if i < 0 || i >= __mimoid_array_len arr then __outsideArray () else __mimoid_array_get arr i

    /// `arr.[i] <- v`
    let __setArrayItem arr i v =
        if i < 0 || i >= __mimoid_array_len arr then __outsideArray () else __mimoid_array_set arr i v

    /// `s.[i]`
    let __byteItem s i =
        if i < 0 || i >= __mimoid_str_len s then __outsideArray () else __mimoid_str_at s i

    /// `a.[start..finish] <- b`, which writes nothing when it stops.
    let __setSlice a start finish b =
        let count = finish - start + 1
        if count > 0 then
            if start < 0 || start + count > __mimoid_array_len a then
                __argument "destinationArray" "Destination array was not long enough. Check the destination index, length, and the array's lower bounds."
            else if count > __mimoid_array_len b then
                __argument "sourceArray" "Source array was not long enough. Check the source index, length, and the array's lower bounds."
            else
                // `a` and `b` may be one array, whose items move to higher indexes.
                let rec go i =
                    if i >= 0 then
                        __mimoid_array_set a (start + i) (__mimoid_array_get b i)
                        go (i - 1)
                go (count - 1)

    let (|>) x f = f x
    let (<|) f x = f x
    let (>>) f g x = g (f x)
    let (<<) f g x = f (g x)

[<AutoOpen>]
module __Ref =
    type Ref<'T> =
        { mutable contents: 'T }
        member r.Value
            with get () = r.contents
            and set v = r.contents <- v

    let ref x = { contents = x }
    let (!) r = r.contents
    let (:=) r v = r.contents <- v

module Option =
    let isSome opt =
        match opt with
        | Some _ -> true
        | None -> false
    let isNone opt =
        match opt with
        | Some _ -> false
        | None -> true
    let get opt =
        match opt with
        | Some v -> v
        | None -> __argument "option" "The option value was None"
    let map f opt =
        match opt with
        | Some v -> Some (f v)
        | None -> None
    let map2 f a b =
        match a, b with
        | Some x, Some y -> Some (f x y)
        | _ -> None
    let map3 f a b c =
        match a, b, c with
        | Some x, Some y, Some z -> Some (f x y z)
        | _ -> None
    let bind f opt =
        match opt with
        | Some v -> f v
        | None -> None
    let filter pred opt =
        match opt with
        | Some v -> if pred v then Some v else None
        | None -> None
    let defaultValue defVal opt =
        match opt with
        | Some v -> v
        | None -> defVal
    let defaultWith defThunk opt =
        match opt with
        | Some v -> v
        | None -> defThunk ()
    let orElse other opt =
        match opt with
        | Some _ -> opt
        | None -> other
    let orElseWith otherThunk opt =
        match opt with
        | Some _ -> opt
        | None -> otherThunk ()
    let iter f opt =
        match opt with
        | Some v -> f v
        | None -> ()
    let fold f acc opt =
        match opt with
        | Some v -> f acc v
        | None -> acc
    let foldBack f opt acc =
        match opt with
        | Some v -> f v acc
        | None -> acc
    let exists pred opt =
        match opt with
        | Some v -> pred v
        | None -> false
    let forall pred opt =
        match opt with
        | Some v -> pred v
        | None -> true
    let count opt =
        match opt with
        | Some _ -> 1
        | None -> 0
    let contains x opt =
        match opt with
        | Some v -> v = x
        | None -> false
    let toList opt =
        match opt with
        | Some v -> [v]
        | None -> []
    let toArray opt =
        match opt with
        | Some v -> [| v |]
        | None -> [||]
    let ofObj x = if x = 0 then None else Some x
    let toObj opt =
        match opt with
        | Some v -> v
        | None -> 0

module ValueOption =
    let isSome opt =
        match opt with
        | ValueSome _ -> true
        | ValueNone -> false
    let isNone opt =
        match opt with
        | ValueSome _ -> false
        | ValueNone -> true
    let get opt =
        match opt with
        | ValueSome v -> v
        | ValueNone -> __argument "option" "The option value was None"
    let map f opt =
        match opt with
        | ValueSome v -> ValueSome (f v)
        | ValueNone -> ValueNone
    let bind f opt =
        match opt with
        | ValueSome v -> f v
        | ValueNone -> ValueNone
    let filter pred opt =
        match opt with
        | ValueSome v -> if pred v then ValueSome v else ValueNone
        | ValueNone -> ValueNone
    let defaultValue defVal opt =
        match opt with
        | ValueSome v -> v
        | ValueNone -> defVal
    let defaultWith defThunk opt =
        match opt with
        | ValueSome v -> v
        | ValueNone -> defThunk ()
    let orElse other opt =
        match opt with
        | ValueSome _ -> opt
        | ValueNone -> other
    let orElseWith otherThunk opt =
        match opt with
        | ValueSome _ -> opt
        | ValueNone -> otherThunk ()
    let iter f opt =
        match opt with
        | ValueSome v -> f v
        | ValueNone -> ()
    let fold f acc opt =
        match opt with
        | ValueSome v -> f acc v
        | ValueNone -> acc
    let exists pred opt =
        match opt with
        | ValueSome v -> pred v
        | ValueNone -> false
    let forall pred opt =
        match opt with
        | ValueSome v -> pred v
        | ValueNone -> true
    let count opt =
        match opt with
        | ValueSome _ -> 1
        | ValueNone -> 0
    let contains x opt =
        match opt with
        | ValueSome v -> v = x
        | ValueNone -> false
    let toOption opt =
        match opt with
        | ValueSome v -> Some v
        | ValueNone -> None
    let ofOption opt =
        match opt with
        | Some v -> ValueSome v
        | None -> ValueNone
    let toList opt =
        match opt with
        | ValueSome v -> [v]
        | ValueNone -> []
    let toArray opt =
        match opt with
        | ValueSome v -> [| v |]
        | ValueNone -> [||]

module Result =
    let isOk r =
        match r with
        | Ok _ -> true
        | Error _ -> false
    let isError r =
        match r with
        | Ok _ -> false
        | Error _ -> true
    let map f r =
        match r with
        | Ok v -> Ok (f v)
        | Error e -> Error e
    let mapError f r =
        match r with
        | Ok v -> Ok v
        | Error e -> Error (f e)
    let bind f r =
        match r with
        | Ok v -> f v
        | Error e -> Error e
    let defaultValue defVal r =
        match r with
        | Ok v -> v
        | Error _ -> defVal
    let defaultWith defFn r =
        match r with
        | Ok v -> v
        | Error e -> defFn e
    let toOption r =
        match r with
        | Ok v -> Some v
        | Error _ -> None
    let toValueOption r =
        match r with
        | Ok v -> ValueSome v
        | Error _ -> ValueNone
    let iter f r =
        match r with
        | Ok v -> f v
        | Error _ -> ()
    let exists pred r =
        match r with
        | Ok v -> pred v
        | Error _ -> false
    let forall pred r =
        match r with
        | Ok v -> pred v
        | Error _ -> true
    let fold f acc r =
        match r with
        | Ok v -> f acc v
        | Error _ -> acc
    let contains x r =
        match r with
        | Ok v -> v = x
        | Error _ -> false

module __CoreList =
    let isEmpty xs =
        match xs with
        | [] -> true
        | _ -> false
    let singleton x = [x]
    let head xs =
        match xs with
        | x :: _ -> x
        | [] -> __emptyList ()
    let tail xs =
        match xs with
        | _ :: rest -> rest
        | [] -> __emptyList ()
    let tryHead xs =
        match xs with
        | x :: _ -> Some x
        | [] -> None
    let rec last xs =
        match xs with
        | [x] -> x
        | _ :: rest -> last rest
        | [] -> __emptyList ()
    let rec tryLast xs =
        match xs with
        | [x] -> Some x
        | _ :: rest -> tryLast rest
        | [] -> None
    let rec lengthLoop acc xs =
        match xs with
        | [] -> acc
        | _ :: rest -> lengthLoop (acc + 1) rest
    let length xs = lengthLoop 0 xs
    let rec revLoop acc xs =
        match xs with
        | [] -> acc
        | x :: rest -> revLoop (x :: acc) rest
    let rev xs = revLoop [] xs
    let rec fold f acc xs =
        match xs with
        | [] -> acc
        | x :: rest -> fold f (f acc x) rest
    let append xs ys = fold (fun acc x -> x :: acc) ys (rev xs)
    /// The reverse of `before`, and then `after`.
    let __onto before after = fold (fun acc x -> x :: acc) after before
    /// The UTF-16 code units of a string. Only the lowering calls it.
    let __textItems (s: string) =
        let rec go i acc =
            if i >= __mimoid_str_len s then rev acc
            else
                let c = __codePoint s i
                if c < 128 then go (i + 1) (c :: acc)
                else if c < 2048 then go (i + 2) (c :: acc)
                else if c < 65536 then go (i + 3) (c :: acc)
                else go (i + 4) (56320 + c % 1024 :: 55232 + c / 1024 :: acc)
        go 0 []
    let map f xs =
        let rec go acc rest =
            match rest with
            | [] -> rev acc
            | x :: tl -> go (f x :: acc) tl
        go [] xs
    let mapi f xs =
        let rec go i acc rest =
            match rest with
            | [] -> rev acc
            | x :: tl -> go (i + 1) (f i x :: acc) tl
        go 0 [] xs
    let filter pred xs =
        let rec go acc rest =
            match rest with
            | [] -> rev acc
            | x :: tl -> if pred x then go (x :: acc) tl else go acc tl
        go [] xs
    let choose f xs =
        let rec go acc rest =
            match rest with
            | [] -> rev acc
            | x :: tl ->
                match f x with
                | Some v -> go (v :: acc) tl
                | None -> go acc tl
        go [] xs
    let concat lists =
        let rec revConcat acc ls =
            match ls with
            | [] -> rev acc
            | xs :: rest -> revConcat (fold (fun a x -> x :: a) acc xs) rest
        revConcat [] lists
    let collect f xs = concat (map f xs)
    let foldBack f xs acc = fold (fun a x -> f x a) acc (rev xs)
    let reduce f xs =
        match xs with
        | [] -> __emptyList ()
        | x :: tl -> fold f x tl
    let scan f state xs =
        let rec go s acc rest =
            match rest with
            | [] -> rev acc
            | x :: tl ->
                let s2 = f s x
                go s2 (s2 :: acc) tl
        go state [state] xs
    let rec iter f xs =
        match xs with
        | [] -> ()
        | x :: tl ->
            f x
            iter f tl
    let iteri f xs =
        let rec go i rest =
            match rest with
            | [] -> ()
            | x :: tl ->
                f i x
                go (i + 1) tl
        go 0 xs
    let rec exists pred xs =
        match xs with
        | [] -> false
        | x :: tl -> if pred x then true else exists pred tl
    let rec forall pred xs =
        match xs with
        | [] -> true
        | x :: tl -> if pred x then forall pred tl else false
    let rec tryFind pred xs =
        match xs with
        | [] -> None
        | x :: tl -> if pred x then Some x else tryFind pred tl
    let find pred xs =
        match tryFind pred xs with
        | Some x -> x
        | None -> __notFound ()
    let rec tryPick f xs =
        match xs with
        | [] -> None
        | x :: tl ->
            match f x with
            | Some _ as r -> r
            | None -> tryPick f tl
    let pick f xs =
        match tryPick f xs with
        | Some v -> v
        | None -> __notFound ()
    let contains x xs = exists (fun y -> y = x) xs
    let init count f =
        let rec go i acc =
            if i < 0 then acc else go (i - 1) (f i :: acc)
        go (count - 1) []
    let replicate count x = init count (fun _ -> x)
    let rec item idx xs =
        match xs with
        | [] -> __argument "index" "The index was outside the range of elements in the list."
        | x :: tl -> if idx = 0 then x else item (idx - 1) tl
    /// `xs.[idx]`
    let __listItem xs idx =
        let rec go i rest =
            match rest with
            | [] -> __argument "n" "The index was outside the range of elements in the list."
            | x :: tl -> if i = 0 then x else go (i - 1) tl
        if idx < 0 then __argument "n" "The input must be non-negative." else go idx xs
    let rec tryItem idx xs =
        match xs with
        | [] -> None
        | x :: tl -> if idx = 0 then Some x else if idx < 0 then None else tryItem (idx - 1) tl
    let take count xs =
        let rec go n acc rest =
            if n <= 0 then rev acc
            else
                match rest with
                | [] ->
                    let head = "The input sequence has an insufficient number of elements.\nThe list was "
                    let message = __mimoid_str_concat head (__elements n)
                    __invalidOperation (__mimoid_str_concat message " shorter than the index")
                | x :: tl -> go (n - 1) (x :: acc) tl
        go count [] xs
    let truncate count xs =
        let rec go n acc rest =
            if n <= 0 then rev acc
            else
                match rest with
                | [] -> rev acc
                | x :: tl -> go (n - 1) (x :: acc) tl
        go count [] xs
    let indexed xs = mapi (fun i x -> (i, x)) xs
    let unzip pairs =
        let rec go a b rest =
            match rest with
            | [] -> (rev a, rev b)
            | (x, y) :: tl -> go (x :: a) (y :: b) tl
        go [] [] pairs
    let partition pred xs =
        let rec go t f rest =
            match rest with
            | [] -> (rev t, rev f)
            | x :: tl -> if pred x then go (x :: t) f tl else go t (x :: f) tl
        go [] [] xs
    let distinct xs =
        let rec go acc rest =
            match rest with
            | [] -> rev acc
            | x :: tl -> if contains x acc then go acc tl else go (x :: acc) tl
        go [] xs
    let distinctBy proj xs =
        let rec go seen acc rest =
            match rest with
            | [] -> rev acc
            | x :: tl ->
                let k = proj x
                if contains k seen then go seen acc tl else go (k :: seen) (x :: acc) tl
        go [] [] xs
    /// `distinctBy proj xs` where `eq` compares the keys. Only the lowering calls it.
    let __distinctWith eq proj xs =
        let rec go seen acc rest =
            match rest with
            | [] -> rev acc
            | x :: tl ->
                let k = proj x
                if exists (fun y -> eq y k) seen then go seen acc tl else go (k :: seen) (x :: acc) tl
        go [] [] xs
    /// The first item of `xs` whose key is not worse than those after it, where `better a b` tells
    /// whether the key `a` is better than the key `b`. Only the lowering calls it.
    let __bestWith better proj xs =
        match xs with
        | [] -> __emptySequence "list"
        | x :: tl ->
            let (best, _) =
                fold (fun (bx, bk) y ->
                    let yk = proj y
                    if better yk bk then (y, yk) else (bx, bk)) (x, proj x) tl
            best
    let rec sortWith cmp xs =
        let rec insert x sorted =
            match sorted with
            | [] -> [x]
            | y :: tl -> if cmp x y <= 0 then x :: sorted else y :: insert x tl
        fold (fun acc x -> insert x acc) [] xs
    let sortBy proj xs =
        sortWith (fun a b ->
            let ka = proj a
            let kb = proj b
            if ka < kb then -1 else if ka > kb then 1 else 0) xs
    let sort xs = sortWith (fun a b -> if a < b then -1 else if a > b then 1 else 0) xs
    let sortDescending xs = sortWith (fun a b -> if a > b then -1 else if a < b then 1 else 0) xs
    let sortByDescending proj xs =
        sortWith (fun a b ->
            let ka = proj a
            let kb = proj b
            if ka > kb then -1 else if ka < kb then 1 else 0) xs
    let sum xs = fold (fun a x -> a + x) 0 xs
    let sumBy proj xs = fold (fun a x -> a + proj x) 0 xs
    /// `xs`, which has at least one item.
    let __filled param xs = if isEmpty xs then __emptySequence param else xs
    let min xs = reduce (fun a x -> if x < a then x else a) (__filled "list" xs)
    let max xs = reduce (fun a x -> if x > a then x else a) (__filled "list" xs)
    let minBy proj xs =
        match xs with
        | [] -> __emptySequence "list"
        | x :: tl ->
            let (best, _) =
                fold (fun (bx, bk) y ->
                    let yk = proj y
                    if yk < bk then (y, yk) else (bx, bk)) (x, proj x) tl
            best
    let maxBy proj xs =
        match xs with
        | [] -> __emptySequence "list"
        | x :: tl ->
            let (best, _) =
                fold (fun (bx, bk) y ->
                    let yk = proj y
                    if yk > bk then (y, yk) else (bx, bk)) (x, proj x) tl
            best
    let rec pairwise xs =
        match xs with
        | x :: (y :: _ as tl) -> (x, y) :: pairwise tl
        | _ -> []
    let chunkBySize size xs =
        let rec go cur curLen acc rest =
            match rest with
            | [] -> if curLen = 0 then rev acc else rev (rev cur :: acc)
            | x :: tl ->
                if curLen + 1 = size then go [] 0 (rev (x :: cur) :: acc) tl
                else go (x :: cur) (curLen + 1) acc tl
        go [] 0 [] xs
    let windowed size xs =
        let rec go acc rest =
            if length rest < size then rev acc
            else
                match rest with
                | [] -> rev acc
                | _ :: tl -> go (take size rest :: acc) tl
        go [] xs
    let toArray xs =
        let len = length xs
        let arr = __mimoid_array_new len 0
        iteri (fun i x -> __mimoid_array_set arr i x) xs
        arr
    let ofArray arr =
        let len = __mimoid_array_len arr
        let rec go i acc =
            if i < 0 then acc else go (i - 1) (__mimoid_array_get arr i :: acc)
        go (len - 1) []

/// The functions that read sequences. A sequence is a list, an array, a string, or a value that
/// `__mimoid_seq` makes of the function that begins to read it.
module __Sequence =
    /// What reading gives: the item, the function that reads on, and the function to call instead
    /// when nobody reads on. When a function that reads throws, nothing is left to call.
    type Step<'T> =
        | End
        | Item of 'T * (unit -> Step<'T>) * (unit -> unit)
        /// An item that is computed when it is needed.
        | Delayed of (unit -> 'T) * (unit -> Step<'T>) * (unit -> unit)

    let __noStop () = ()
    let rec __listStep xs =
        match xs with
        | [] -> End
        | x :: tl -> Item (x, (fun () -> __listStep tl), __noStop)
    let rec __arrayStep arr i =
        if i >= __mimoid_array_len arr then End
        else Item (__mimoid_array_get arr i, (fun () -> __arrayStep arr (i + 1)), __noStop)
    /// Begin to read a collection.
    let __open s =
        match __mimoid_kind s with
        | 1 -> __listStep (__mimoid_cast s)
        | 2 -> __arrayStep (__mimoid_cast s) 0
        | 3 -> __listStep (__CoreList.__textItems (__mimoid_cast s))
        | 4 -> __mimoid_seq_start s
        | _ -> __mimoid_no_sequence ()
    /// `f ()`. An exception goes on after `stop ()`.
    let __guard stop f =
        try f ()
        with e ->
            stop ()
            __mimoid_throw e
    let __both first second = try first () finally second ()
    /// The set `s` as a sequence, which .NET writes and compares as a set
    let __ofSet s = __mimoid_seq_set (fun () -> __listStep s)
    /// `s` as a sequence. A list may be a map, or a set when the type of `s` is not known.
    let __ofUnknown s =
        if __mimoid_kind s = 1 then
            __mimoid_seq_unknown (fun () -> __listStep (__mimoid_cast s))
        else __mimoid_cast s
    /// Read no further than this step.
    let __cancel step =
        match step with
        | End -> ()
        | Item (_, _, stop) -> stop ()
        | Delayed (_, _, stop) -> stop ()
    /// The step with its item computed.
    let __settle step =
        match step with
        | Delayed (compute, rest, stop) -> Item (__guard stop compute, rest, stop)
        | _ -> step

    let fold f acc s =
        let rec go acc step =
            match __settle step with
            | Item (x, rest, stop) ->
                let next = __guard stop (fun () -> f acc x)
                go next (rest ())
            | _ -> acc
        go acc (__open s)
    let iter f s =
        let rec go step =
            match __settle step with
            | Item (x, rest, stop) ->
                let _ = __guard stop (fun () -> f x)
                go (rest ())
            | _ -> ()
        go (__open s)
    let toList s =
        if __mimoid_kind s = 1 then __mimoid_cast s
        else __CoreList.rev (fold (fun acc x -> x :: acc) [] s)
    /// `write` with each of the first `count` items and the result so far, and then `close` with
    /// the number of the items, which is -1 when there are more. `fail` gives the result when
    /// reading throws.
    let __show count write close fail acc s =
        let rec go n acc step =
            match __settle step with
            | Item (x, rest, stop) ->
                if n = count then
                    stop ()
                    close (0 - 1) acc
                else
                    let next = __guard stop (fun () -> write n x acc)
                    go (n + 1) next (rest ())
            | _ -> close n acc
        try go 0 acc (__open s) with e -> fail e
    /// The items of the lists that `f` gives.
    let __collectToList f s =
        __CoreList.rev (fold (fun acc x -> fold (fun acc y -> y :: acc) acc (f x)) [] s)

    let __item x rest = Item (x, rest, __noStop)
    let __end () = End
    let delay f = __mimoid_seq (fun () -> __open (f ()))
    /// The step with this item and those after it computed.
    let rec __computed step =
        match __settle step with
        | Item (x, rest, stop) ->
            Item (x, (fun () -> __computed (rest ())), stop)
        | _ -> End
    /// The items of `a`, and then what `next` begins to read
    let __andThen a next =
        let rec go step =
            match __settle step with
            | Item (x, rest, stop) -> Item (x, (fun () -> go (rest ())), stop)
            | _ -> next ()
        __mimoid_seq (fun () -> go (__open a))
    /// The items of the sequences that `f` gives. The inner sequence is stopped first.
    let collect f s =
        let rec outer step =
            match __settle step with
            | Item (x, rest, stop) -> inner (fun () -> __open (f x)) rest stop
            | _ -> End
        and inner next rest stop =
            match __guard stop (fun () -> __settle (next ())) with
            | Item (y, next, own) ->
                Item (y, (fun () -> inner next rest stop), (fun () -> __both own stop))
            | _ -> outer (rest ())
        __mimoid_seq (fun () -> outer (__open s))
    let __while guard body =
        let rec go step =
            match __settle step with
            | Item (x, rest, stop) -> Item (x, (fun () -> go (rest ())), stop)
            | _ -> if guard () then go (__open (body ())) else End
        __mimoid_seq (fun () -> go End)
    let __tryFinally body last =
        let rec go next =
            match __guard last (fun () -> __settle (next ())) with
            | Item (x, rest, stop) ->
                Item (x, (fun () -> go rest), (fun () -> __both stop last))
            | _ ->
                last ()
                End
        __mimoid_seq (fun () -> go (fun () -> __open (body ())))
    let __tryWith body handler =
        let rec go next =
            let read = try Ok (next ()) with e -> Error e
            match read with
            | Error e -> __open (handler e)
            | Ok step ->
                match step with
                | End -> End
                | Item (x, rest, stop) -> Item (x, (fun () -> go rest), stop)
                | Delayed (compute, rest, stop) ->
                    Delayed (compute, (fun () -> go rest), stop)
        __mimoid_seq (fun () -> go (fun () -> __open (body ())))

module List =
    let __filled xs = __CoreList.__filled "list" xs
    let empty = []
    let isEmpty xs = __CoreList.isEmpty xs
    let singleton x = __CoreList.singleton x
    let head xs = __CoreList.head xs
    let tail xs = __CoreList.tail xs
    let tryHead xs = __CoreList.tryHead xs
    let last xs = __CoreList.last xs
    let tryLast xs = __CoreList.tryLast xs
    let length xs = __CoreList.length xs
    let rev xs = __CoreList.rev xs
    let fold f acc xs = __CoreList.fold f acc xs
    let append xs ys = __CoreList.append xs ys
    let map f xs = __CoreList.map f xs
    let mapi f xs = __CoreList.mapi f xs
    let map2 f xs ys =
        let rec go acc xs ys =
            match xs, ys with
            | [], [] -> __CoreList.rev acc
            | x :: xt, y :: yt -> go (f x y :: acc) xt yt
            | [], _ -> __differentLengths "list1" (__CoreList.length ys) "list2"
            | _ -> __differentLengths "list2" (__CoreList.length xs) "list1"
        go [] xs ys
    let filter pred xs = __CoreList.filter pred xs
    let choose f xs = __CoreList.choose f xs
    let concat lists = __CoreList.concat (__Sequence.toList lists)
    let collect f xs = __CoreList.collect f xs
    let foldBack f xs acc = __CoreList.foldBack f xs acc
    let reduce f xs = __CoreList.reduce f xs
    let scan f state xs = __CoreList.scan f state xs
    let iter f xs = __CoreList.iter f xs
    let iteri f xs = __CoreList.iteri f xs
    let exists pred xs = __CoreList.exists pred xs
    let forall pred xs = __CoreList.forall pred xs
    let tryFind pred xs = __CoreList.tryFind pred xs
    let find pred xs = __CoreList.find pred xs
    let tryPick f xs = __CoreList.tryPick f xs
    let pick f xs = __CoreList.pick f xs
    let contains x xs = __CoreList.contains x xs
    let init count f =
        __checkNonNegative "count" count
        __CoreList.init count f
    let replicate count x =
        if count < 0 then __argument "count" "The input must be non-negative."
        else __CoreList.replicate count x
    let item idx xs = __CoreList.item idx xs
    let tryItem idx xs = __CoreList.tryItem idx xs
    let take count xs =
        __checkNonNegative "count" count
        let rec go n acc rest =
            if n = 0 then __CoreList.rev acc
            else
                match rest with
                | [] ->
                    let head = "The input sequence has an insufficient number of elements.\nThe list was "
                    let message = __mimoid_str_concat head (__elements n)
                    __invalidOperation (__mimoid_str_concat message " shorter than the index")
                | x :: tl -> go (n - 1) (x :: acc) tl
        go count [] xs
    let truncate count xs = __CoreList.truncate count xs
    let skip count xs =
        let rec go n rest =
            if n <= 0 then rest
            else
                match rest with
                | [] ->
                    let head = "The index is outside the legal range.\ncount = "
                    let message = __withNumber head count ", distance past the list = "
                    __outOfRange "count" (__withNumber message n "")
                | _ :: tl -> go (n - 1) tl
        go count xs
    let indexed xs = __CoreList.indexed xs
    let zip xs ys = map2 (fun x y -> (x, y)) xs ys
    let unzip pairs = __CoreList.unzip pairs
    let partition pred xs = __CoreList.partition pred xs
    let distinct xs = __CoreList.distinct xs
    let distinctBy proj xs = __CoreList.distinctBy proj xs
    let sortWith cmp xs = __CoreList.sortWith cmp xs
    let sortBy proj xs = __CoreList.sortBy proj xs
    let sort xs = __CoreList.sort xs
    let sortDescending xs = __CoreList.sortDescending xs
    let sortByDescending proj xs = __CoreList.sortByDescending proj xs
    let sum xs = __CoreList.sum xs
    let sumBy proj xs = __CoreList.sumBy proj xs
    let min xs = __CoreList.min xs
    let max xs = __CoreList.max xs
    let minBy proj xs = __CoreList.minBy proj xs
    let maxBy proj xs = __CoreList.maxBy proj xs
    let pairwise xs = __CoreList.pairwise xs
    let chunkBySize size xs =
        __checkPositive "chunkSize" size
        __CoreList.chunkBySize size xs
    let windowed size xs =
        __checkPositive "windowSize" size
        __CoreList.windowed size xs
    let toArray xs = __CoreList.toArray xs
    let ofArray arr = __CoreList.ofArray arr
    let ofSeq s = __Sequence.toList s
    let toSeq s = s

module Array =
    let empty = [||]
    let length arr = __mimoid_array_len arr
    let __filled arr = if __mimoid_array_len arr = 0 then __emptyArray () else arr
    let isEmpty arr = __mimoid_array_len arr = 0
    let get arr i = __arrayItem arr i
    let set arr i v = __setArrayItem arr i v
    let __count n =
        __checkNonNegative "count" n
        n
    let zeroCreate n = __mimoid_array_new (__count n) 0
    let create n v = __mimoid_array_new (__count n) v
    let singleton x = [| x |]
    let __init n f =
        let arr = __mimoid_array_new n 0
        let rec go i =
            if i < n then
                __mimoid_array_set arr i (f i)
                go (i + 1)
        go 0
        arr
    let init n f = __init (__count n) f
    let copy arr = __init (__mimoid_array_len arr) (fun i -> __mimoid_array_get arr i)
    let map f arr = __init (__mimoid_array_len arr) (fun i -> f (__mimoid_array_get arr i))
    let mapi f arr = __init (__mimoid_array_len arr) (fun i -> f i (__mimoid_array_get arr i))
    let map2 f a b =
        let n = __mimoid_array_len a
        let m = __mimoid_array_len b
        if n <> m then
            let head = __withNumber "The arrays have different lengths.\narray1.Length = " n ", array2.Length = "
            __argument "array1" (__withNumber head m "")
        __init n (fun i -> f (__mimoid_array_get a i) (__mimoid_array_get b i))
    let iter f arr =
        let n = __mimoid_array_len arr
        let rec go i =
            if i < n then
                f (__mimoid_array_get arr i)
                go (i + 1)
        go 0
    let iteri f arr =
        let n = __mimoid_array_len arr
        let rec go i =
            if i < n then
                f i (__mimoid_array_get arr i)
                go (i + 1)
        go 0
    let fold f acc arr =
        let n = __mimoid_array_len arr
        let rec go i a =
            if i >= n then a else go (i + 1) (f a (__mimoid_array_get arr i))
        go 0 acc
    let foldBack f arr acc =
        let rec go i a =
            if i < 0 then a else go (i - 1) (f (__mimoid_array_get arr i) a)
        go (__mimoid_array_len arr - 1) acc
    let reduce f arr =
        let n = __mimoid_array_len arr
        if n = 0 then __emptyArray ()
        else
            let rec go i a =
                if i >= n then a else go (i + 1) (f a (__mimoid_array_get arr i))
            go 1 (__mimoid_array_get arr 0)
    let toList arr = __CoreList.ofArray arr
    let ofList xs = __CoreList.toArray xs
    let toSeq arr = __Sequence.delay (fun () -> arr)
    let ofSeq s = __CoreList.toArray (__Sequence.toList s)
    let filter pred arr = __CoreList.toArray (__CoreList.filter pred (__CoreList.ofArray arr))
    let choose f arr = __CoreList.toArray (__CoreList.choose f (__CoreList.ofArray arr))
    let collect f arr = __CoreList.toArray (__CoreList.collect (fun x -> __CoreList.ofArray (f x)) (__CoreList.ofArray arr))
    let append a b = __CoreList.toArray (__CoreList.append (__CoreList.ofArray a) (__CoreList.ofArray b))
    let concat arrs = __CoreList.toArray (__CoreList.collect __CoreList.ofArray (__Sequence.toList arrs))
    let rev arr =
        let n = __mimoid_array_len arr
        __init n (fun i -> __mimoid_array_get arr (n - 1 - i))
    let exists pred arr =
        let n = __mimoid_array_len arr
        let rec go i =
            if i >= n then false
            else if pred (__mimoid_array_get arr i) then true
            else go (i + 1)
        go 0
    let forall pred arr =
        let n = __mimoid_array_len arr
        let rec go i =
            if i >= n then true
            else if pred (__mimoid_array_get arr i) then go (i + 1)
            else false
        go 0
    let tryFind pred arr =
        let n = __mimoid_array_len arr
        let rec go i =
            if i >= n then None
            else
                let x = __mimoid_array_get arr i
                if pred x then Some x else go (i + 1)
        go 0
    let find pred arr =
        match tryFind pred arr with
        | Some x -> x
        | None -> __notFound ()
    let tryPick f arr =
        let n = __mimoid_array_len arr
        let rec go i =
            if i >= n then None
            else
                match f (__mimoid_array_get arr i) with
                | Some _ as r -> r
                | None -> go (i + 1)
        go 0
    let pick f arr =
        match tryPick f arr with
        | Some v -> v
        | None -> __notFound ()
    let contains x arr = exists (fun y -> y = x) arr
    let __sub arr start count = __init count (fun i -> __mimoid_array_get arr (start + i))
    let sub arr start count =
        let n = __mimoid_array_len arr
        __checkNonNegative "startIndex" start
        __checkNonNegative "count" count
        if count > n - start then __beyondArray count n else __sub arr start count
    let __blit src srcIdx dst dstIdx count =
        let rec go i =
            if i < count then
                __mimoid_array_set dst (dstIdx + i) (__mimoid_array_get src (srcIdx + i))
                go (i + 1)
        // An array that is copied to a later place of itself is read from the end.
        let rec back i =
            if i >= 0 then
                __mimoid_array_set dst (dstIdx + i) (__mimoid_array_get src (srcIdx + i))
                back (i - 1)
        if srcIdx < dstIdx then back (count - 1) else go 0
    let blit src srcIdx dst dstIdx count =
        let isNegative = "') must be greater than or equal to '0'."
        let tooShort (kind: string) (param: string) (index: string) =
            let head = __mimoid_str_concat kind " array was not long enough. Check the "
            let rest = " index, length, and the array's lower bounds."
            __argument param (__mimoid_str_concat head (__mimoid_str_concat index rest))
        if count < 0 then __outOfRangeValue "length" count "') must be a non-negative value."
        else if srcIdx < 0 then __outOfRangeValue "sourceIndex" srcIdx isNegative
        else if dstIdx < 0 then __outOfRangeValue "destinationIndex" dstIdx isNegative
        else if count > __mimoid_array_len src - srcIdx then tooShort "Source" "sourceArray" "source"
        else if count > __mimoid_array_len dst - dstIdx then
            tooShort "Destination" "destinationArray" "destination"
        else __blit src srcIdx dst dstIdx count
    let fill arr start count v =
        __checkNonNegative "targetIndex" start
        __checkNonNegative "count" count
        let room = __mimoid_array_len arr - start
        let size = if count < room then count else room
        let rec go i =
            if i < size then
                __mimoid_array_set arr (start + i) v
                go (i + 1)
        go 0
        if count > 0 && count > room then __outsideArray ()
    let item i arr = __arrayItem arr i
    let tryItem i arr =
        if i >= 0 && i < __mimoid_array_len arr then Some (__mimoid_array_get arr i) else None
    let head arr =
        if __mimoid_array_len arr = 0 then __emptyArray () else __mimoid_array_get arr 0
    let tryHead arr = tryItem 0 arr
    let last arr =
        let n = __mimoid_array_len arr
        if n = 0 then __emptyArray () else __mimoid_array_get arr (n - 1)
    let tryLast arr =
        let n = __mimoid_array_len arr
        if n = 0 then None else Some (__mimoid_array_get arr (n - 1))
    let take n arr =
        __checkNonNegative "count" n
        if n > __mimoid_array_len arr then
            __invalidOperation "The input sequence has an insufficient number of elements."
        else __sub arr 0 n
    let skip n arr =
        let len = __mimoid_array_len arr
        let from = if n < 0 then 0 else n
        if from > len then __beyondArray n len else __sub arr from (len - from)
    let truncate n arr =
        let len = __mimoid_array_len arr
        let k = if n < len then n else len
        __sub arr 0 (if k < 0 then 0 else k)
    let indexed arr = mapi (fun i x -> (i, x)) arr
    let zip a b = map2 (fun x y -> (x, y)) a b
    let unzip arr =
        let n = __mimoid_array_len arr
        let a = zeroCreate n
        let b = zeroCreate n
        let rec go i =
            if i < n then
                let (x, y) = __mimoid_array_get arr i
                __mimoid_array_set a i x
                __mimoid_array_set b i y
                go (i + 1)
        go 0
        (a, b)
    let partition pred arr =
        let (a, b) = __CoreList.partition pred (__CoreList.ofArray arr)
        (__CoreList.toArray a, __CoreList.toArray b)
    let distinct arr = __CoreList.toArray (__CoreList.distinct (__CoreList.ofArray arr))
    let sortWith cmp arr = __CoreList.toArray (__CoreList.sortWith cmp (__CoreList.ofArray arr))
    let sortBy proj arr = __CoreList.toArray (__CoreList.sortBy proj (__CoreList.ofArray arr))
    let sort arr = __CoreList.toArray (__CoreList.sort (__CoreList.ofArray arr))
    let sortInPlaceWith cmp arr =
        let sorted = sortWith cmp arr
        blit sorted 0 arr 0 (__mimoid_array_len arr)
    let sortInPlaceBy proj arr =
        let sorted = sortBy proj arr
        blit sorted 0 arr 0 (__mimoid_array_len arr)
    let sortInPlace arr =
        let sorted = sort arr
        blit sorted 0 arr 0 (__mimoid_array_len arr)
    let sum arr = fold (fun a x -> a + x) 0 arr
    let sumBy proj arr = fold (fun a x -> a + proj x) 0 arr
    let min arr = reduce (fun a x -> if x < a then x else a) arr
    let max arr = reduce (fun a x -> if x > a then x else a) arr

module Seq =
    let empty = __mimoid_seq_empty (fun () -> __Sequence.__end ())
    let singleton x = __mimoid_seq (fun () -> __Sequence.__item x (fun () -> __Sequence.__end ()))
    let delay f = __Sequence.delay f
    let toList s = __Sequence.toList s
    let toArray s = __CoreList.toArray (__Sequence.toList s)
    let ofList xs = __mimoid_cast xs
    let ofArray arr = delay (fun () -> arr)
    let readonly s = delay (fun () -> s)
    let cast s = delay (fun () -> s)

    let isEmpty s =
        let step = __Sequence.__open s
        __Sequence.__cancel step
        match step with
        | __Sequence.End -> true
        | _ -> false
    let length s =
        let rec go n step =
            match step with
            | __Sequence.End -> n
            | __Sequence.Item (_, rest, _) -> go (n + 1) (rest ())
            | __Sequence.Delayed (_, rest, _) -> go (n + 1) (rest ())
        go 0 (__Sequence.__open s)
    let tryHead s =
        match __Sequence.__settle (__Sequence.__open s) with
        | __Sequence.Item (x, _, stop) ->
            stop ()
            Some x
        | _ -> None
    let head s =
        match tryHead s with
        | Some x -> x
        | None -> __emptySequence "source"
    /// The item `i`, or `missing n` when the sequence ends `n` items before it.
    let __itemOr missing i s =
        let rec go left step =
            match step with
            | __Sequence.End -> missing (left + 1)
            | __Sequence.Item (x, rest, stop) ->
                if left = 0 then
                    stop ()
                    Some x
                else go (left - 1) (rest ())
            | __Sequence.Delayed (compute, rest, stop) ->
                if left = 0 then
                    let x = __Sequence.__guard stop compute
                    stop ()
                    Some x
                else go (left - 1) (rest ())
        go i (__Sequence.__open s)
    let tryItem i s = if i < 0 then None else __itemOr (fun _ -> None) i s
    let item i s =
        if i < 0 then __checkNonNegative "index" i
        let missing n =
            let head = "The input sequence has an insufficient number of elements.\nseq was short by "
            __argument "index" (__mimoid_str_concat head (__elements n))
        match __itemOr missing i s with
        | Some x -> x
        | None -> missing 0
    let fold f acc s = __Sequence.fold f acc s
    let foldBack f s acc = __CoreList.foldBack f (toList s) acc
    let tryLast s = fold (fun _ x -> Some x) None s
    let last s =
        match tryLast s with
        | Some x -> x
        | None -> __emptySequence "source"
    let reduce f s =
        let step acc x =
            match acc with
            | Some y -> Some (f y x)
            | None -> Some x
        match fold step None s with
        | Some x -> x
        | None -> __emptySequence "source"
    let iter f s = __Sequence.iter f s
    let iteri f s =
        let _ = fold (fun i x -> let _ = f i x in i + 1) 0 s
        ()
    let sum s = fold (fun a x -> a + x) 0 s
    let sumBy proj s = fold (fun a x -> a + proj x) 0 s
    let min s = reduce (fun a b -> if b < a then b else a) s
    let max s = reduce (fun a b -> if b > a then b else a) s
    let tryPick f s =
        let rec go step =
            match __Sequence.__settle step with
            | __Sequence.Item (x, rest, stop) ->
                match __Sequence.__guard stop (fun () -> f x) with
                | Some y ->
                    stop ()
                    Some y
                | None -> go (rest ())
            | _ -> None
        go (__Sequence.__open s)
    let pick f s =
        match tryPick f s with
        | Some x -> x
        | None -> __notFound ()
    let tryFind pred s = tryPick (fun x -> if pred x then Some x else None) s
    let find pred s = pick (fun x -> if pred x then Some x else None) s
    let exists pred s =
        match tryFind pred s with
        | Some _ -> true
        | None -> false
    let forall pred s = if exists (fun x -> if pred x then false else true) s then false else true
    let contains x s = exists (fun y -> y = x) s

    let append a b =
        __Sequence.__andThen a (fun () -> __Sequence.__computed (__Sequence.__open b))
    let collect f s = __Sequence.collect f s
    let concat ss = collect (fun s -> s) ss
    let choose f s =
        let rec go step =
            match __Sequence.__settle step with
            | __Sequence.Item (x, rest, stop) ->
                match __Sequence.__guard stop (fun () -> f x) with
                | Some y -> __Sequence.Item (y, (fun () -> go (rest ())), stop)
                | None -> go (rest ())
            | _ -> __Sequence.End
        __mimoid_seq (fun () -> go (__Sequence.__open s))
    let filter pred s = choose (fun x -> if pred x then Some x else None) s
    let map f s = choose (fun x -> Some (f x)) s
    let mapi f s =
        let rec go i step =
            match __Sequence.__settle step with
            | __Sequence.Item (x, rest, stop) ->
                let y = __Sequence.__guard stop (fun () -> f i x)
                __Sequence.Item (y, (fun () -> go (i + 1) (rest ())), stop)
            | _ -> __Sequence.End
        __mimoid_seq (fun () -> go 0 (__Sequence.__open s))
    let indexed s = mapi (fun i x -> (i, x)) s
    let map2 f a b =
        // `stop2` stops the second sequence, of which the last item is read.
        let rec go next1 next2 stop2 =
            match __Sequence.__guard stop2 (fun () -> __Sequence.__settle (next1 ())) with
            | __Sequence.Item (x, rest1, stop1) ->
                match __Sequence.__guard stop1 (fun () -> __Sequence.__settle (next2 ())) with
                | __Sequence.Item (y, rest2, stop2) ->
                    let stop () = __Sequence.__both stop1 stop2
                    let z = __Sequence.__guard stop (fun () -> f x y)
                    __Sequence.Item (z, (fun () -> go rest1 rest2 stop2), stop)
                | _ ->
                    stop1 ()
                    __Sequence.End
            // .NET reads both sequences at each step.
            | _ ->
                __Sequence.__cancel (next2 ())
                __Sequence.End
        __mimoid_seq (fun () ->
            go (fun () -> __Sequence.__open a) (fun () -> __Sequence.__open b) __Sequence.__noStop)
    let zip a b = map2 (fun x y -> (x, y)) a b
    let truncate n s =
        let rec go left next stop =
            if left <= 0 then
                stop ()
                __Sequence.End
            else
                match __Sequence.__settle (next ()) with
                | __Sequence.Item (x, rest, stop) ->
                    __Sequence.Item (x, (fun () -> go (left - 1) rest stop), stop)
                | _ -> __Sequence.End
        __mimoid_seq (fun () -> go n (fun () -> __Sequence.__open s) __Sequence.__noStop)
    let take n s =
        __checkNonNegative "count" n
        let rec go left next stop =
            if left = 0 then
                stop ()
                __Sequence.End
            else
                match __Sequence.__settle (next ()) with
                | __Sequence.Item (x, rest, stop) ->
                    __Sequence.Item (x, (fun () -> go (left - 1) rest stop), stop)
                | _ ->
                    let head = "The input sequence has an insufficient number of elements.: tried to take "
                    let head = __mimoid_str_concat head (__elements left)
                    let found = __mimoid_str_concat " past the end of the seq. Use Seq.truncate to get " (__mimoid_int_to_str n)
                    __invalidOperation (__mimoid_str_concat head (__mimoid_str_concat found " or less elements"))
        __mimoid_seq (fun () -> go n (fun () -> __Sequence.__open s) __Sequence.__noStop)
    let skip n s =
        let rec go i step =
            if i > n then __Sequence.__computed step
            else
                match step with
                | __Sequence.End ->
                    let head = "tried to skip The input sequence has an insufficient number of elements. "
                    let past = __mimoid_str_concat (__mimoid_int_to_str i) " past the end of the seq"
                    __invalidOperation (__mimoid_str_concat head past)
                | __Sequence.Item (_, rest, _) -> go (i + 1) (rest ())
                | __Sequence.Delayed (_, rest, _) -> go (i + 1) (rest ())
        __mimoid_seq (fun () -> go 1 (__Sequence.__open s))
    let takeWhile pred s =
        let rec go step =
            match __Sequence.__settle step with
            | __Sequence.Item (x, rest, stop) ->
                if __Sequence.__guard stop (fun () -> pred x) then
                    __Sequence.Item (x, (fun () -> go (rest ())), stop)
                else
                    stop ()
                    __Sequence.End
            | _ -> __Sequence.End
        __mimoid_seq (fun () -> go (__Sequence.__open s))
    let skipWhile pred s =
        let rec go step =
            match __Sequence.__settle step with
            | __Sequence.Item (x, rest, stop) ->
                if __Sequence.__guard stop (fun () -> pred x) then go (rest ())
                else __Sequence.Item (x, rest, stop)
            | _ -> __Sequence.End
        __mimoid_seq (fun () -> go (__Sequence.__open s))
    let scan f state s =
        let rec go acc step =
            match __Sequence.__settle step with
            | __Sequence.Item (x, rest, stop) ->
                let next = __Sequence.__guard stop (fun () -> f acc x)
                __Sequence.Item (next, (fun () -> go next (rest ())), stop)
            | _ -> __Sequence.End
        __mimoid_seq (fun () -> __Sequence.__item state (fun () -> go state (__Sequence.__open s)))
    let pairwise s =
        let rec go last step =
            match __Sequence.__settle step with
            | __Sequence.Item (x, rest, stop) ->
                __Sequence.Item ((last, x), (fun () -> go x (rest ())), stop)
            | _ -> __Sequence.End
        __mimoid_seq (fun () ->
            match __Sequence.__settle (__Sequence.__open s) with
            | __Sequence.Item (x, rest, _) -> go x (rest ())
            | _ -> __Sequence.End)
    let windowed size s =
        __checkPositive "windowSize" size
        // `last` holds the last items in the reverse order, one less than an array has.
        let rec go n last step =
            match __Sequence.__settle step with
            | __Sequence.Item (x, rest, stop) ->
                let items = x :: last
                if n < size then go (n + 1) items (rest ())
                else
                    let kept = __CoreList.truncate (size - 1) items
                    let window = __CoreList.toArray (__CoreList.rev items)
                    __Sequence.Item (window, (fun () -> go n kept (rest ())), stop)
            | _ -> __Sequence.End
        __mimoid_seq (fun () -> go 1 [] (__Sequence.__open s))
    let chunkBySize size s =
        __checkPositive "chunkSize" size
        let chunk items = __CoreList.toArray (__CoreList.rev items)
        let rec go n items step =
            match __Sequence.__settle step with
            | __Sequence.Item (x, rest, stop) ->
                if n < size then go (n + 1) (x :: items) (rest ())
                else __Sequence.Item (chunk (x :: items), (fun () -> go 1 [] (rest ())), stop)
            | _ ->
                match items with
                | [] -> __Sequence.End
                | _ -> __Sequence.__item (chunk items) (fun () -> __Sequence.End)
        __mimoid_seq (fun () -> go 1 [] (__Sequence.__open s))
    /// `distinctBy proj s` where `eq` compares the keys. The lowering calls it, too.
    let __distinctWith eq proj s =
        let rec go seen step =
            match __Sequence.__settle step with
            | __Sequence.Item (x, rest, stop) ->
                let k = __Sequence.__guard stop (fun () -> proj x)
                if __CoreList.exists (fun y -> eq y k) seen then go seen (rest ())
                else __Sequence.Item (x, (fun () -> go (k :: seen) (rest ())), stop)
            | _ -> __Sequence.End
        __mimoid_seq (fun () -> go [] (__Sequence.__open s))
    let distinctBy proj s = __distinctWith (fun a b -> a = b) proj s
    let distinct s = distinctBy (fun x -> x) s

    let rev s = delay (fun () -> __CoreList.rev (toList s))
    let sort s = delay (fun () -> __CoreList.sort (toList s))
    let sortBy proj s = delay (fun () -> __CoreList.sortBy proj (toList s))
    let sortWith cmp s = delay (fun () -> __CoreList.sortWith cmp (toList s))
    /// `groupBy proj s` where `eq` compares the keys. The lowering calls it.
    let __groupWith eq proj s =
        // The groups with their items in the reverse order
        let rec add k x groups =
            match groups with
            | [] -> [(k, [x])]
            | (own, items) :: tl ->
                if eq own k then (own, x :: items) :: tl else (own, items) :: add k x tl
        delay (fun () ->
            let groups = fold (fun groups x -> add (proj x) x groups) [] s
            __CoreList.map (fun (k, items) -> (k, delay (fun () -> __CoreList.rev items))) groups)
    let groupBy proj s = __groupWith (fun a b -> a = b) proj s

    let initInfinite f =
        let rec go i =
            if i < 0 then __invalidOperation "Enumeration based on System.Int32 exceeded System.Int32.MaxValue."
            else __Sequence.Delayed ((fun () -> f i), (fun () -> go (i + 1)), __Sequence.__noStop)
        __mimoid_seq (fun () -> go 0)
    let init n f =
        __checkNonNegative "count" n
        let rec go i =
            if i >= n then __Sequence.End
            else __Sequence.Delayed ((fun () -> f i), (fun () -> go (i + 1)), __Sequence.__noStop)
        __mimoid_seq (fun () -> go 0)
    let replicate n x =
        if n < 0 then __outOfRange "count" "Specified argument was out of the range of valid values."
        let rec go i =
            if i >= n then __Sequence.End else __Sequence.__item x (fun () -> go (i + 1))
        __mimoid_seq (fun () -> go 0)
    let unfold f state =
        let rec go st =
            match f st with
            | None -> __Sequence.End
            | Some (x, next) -> __Sequence.__item x (fun () -> go next)
        __mimoid_seq (fun () -> go state)

    /// What `cache` knows about an item.
    type CachedItem<'T> =
        | CachedUnread of (unit -> __Sequence.Step<'T>)
        | CachedRead of __Sequence.Step<'T>
        /// The source threw an exception, so it is read from its start again.
        | CachedFailed
    let cache s =
        let start = CachedUnread (fun () -> __Sequence.__open s)
        let first = __mimoid_ref_new start
        // The step of the item `i`, which `cell` knows
        let rec at i cell =
            match __mimoid_ref_get cell with
            | CachedRead step -> step
            | CachedFailed -> again i (at 0 first)
            | CachedUnread next ->
                let read =
                    try Ok (__Sequence.__settle (next ())) with e -> Error e
                match read with
                | Error e ->
                    let _ = __mimoid_ref_set cell CachedFailed
                    let _ = __mimoid_ref_set first start
                    __mimoid_throw e
                | Ok step ->
                    let step =
                        match step with
                        | __Sequence.Item (x, rest, _) ->
                            let after = __mimoid_ref_new (CachedUnread rest)
                            __Sequence.__item x (fun () -> at (i + 1) after)
                        | _ -> __Sequence.End
                    let _ = __mimoid_ref_set cell (CachedRead step)
                    step
        and again i step =
            match step with
            | __Sequence.Item (_, rest, _) -> if i = 0 then step else again (i - 1) (rest ())
            | _ -> step
        __mimoid_seq (fun () -> at 0 first)

module String =
    let length s = __mimoid_str_len s
    let isEmpty s = __mimoid_str_len s = 0
    let IsNullOrEmpty s = if s = 0 then true else __mimoid_str_len s = 0
    let IsNullOrWhiteSpace s =
        if IsNullOrEmpty s then true
        else
            let n = __mimoid_str_len s
            let rec go i =
                if i >= n then true
                else
                    let c = __mimoid_str_at s i
                    if c = 32 || c = 9 || c = 10 || c = 13 then go (i + 1) else false
            go 0
    let concat sep strs =
        let rec go acc first rest =
            match rest with
            | [] -> acc
            | x :: tl ->
                if first then go x false tl
                else go (__mimoid_str_concat acc (__mimoid_str_concat sep x)) false tl
        go "" true (__Sequence.toList strs)
    let init count f =
        __checkNonNegative "count" count
        let rec go i acc =
            if i >= count then acc
            else go (i + 1) (__mimoid_str_concat acc (f i))
        go 0 ""
    let replicate count s =
        __checkNonNegative "count" count
        let rec go i acc =
            if i >= count then acc
            else go (i + 1) (__mimoid_str_concat acc s)
        go 0 ""
    let map f s =
        let n = __mimoid_str_len s
        let rec go i acc =
            if i >= n then acc
            else
                let ch = __mimoid_int_to_char (__mimoid_str_at s i)
                go (i + 1) (__mimoid_str_concat acc (__mimoid_char_to_str (f ch)))
        go 0 ""
    let filter pred s =
        let n = __mimoid_str_len s
        let rec go i acc =
            if i >= n then acc
            else
                let b = __mimoid_str_at s i
                let ch = __mimoid_int_to_char b
                if pred ch then go (i + 1) (__mimoid_str_concat acc (__mimoid_char_to_str b))
                else go (i + 1) acc
        go 0 ""
    let collect f s =
        let n = __mimoid_str_len s
        let rec go i acc =
            if i >= n then acc
            else
                let ch = __mimoid_int_to_char (__mimoid_str_at s i)
                go (i + 1) (__mimoid_str_concat acc (f ch))
        go 0 ""
    let iter f s =
        let n = __mimoid_str_len s
        let rec go i =
            if i < n then
                f (__mimoid_int_to_char (__mimoid_str_at s i))
                go (i + 1)
        go 0
    let iteri f s =
        let n = __mimoid_str_len s
        let rec go i =
            if i < n then
                f i (__mimoid_int_to_char (__mimoid_str_at s i))
                go (i + 1)
        go 0
    let exists pred s =
        let n = __mimoid_str_len s
        let rec go i =
            if i >= n then false
            else if pred (__mimoid_int_to_char (__mimoid_str_at s i)) then true
            else go (i + 1)
        go 0
    let forall pred s =
        let n = __mimoid_str_len s
        let rec go i =
            if i >= n then true
            else if pred (__mimoid_int_to_char (__mimoid_str_at s i)) then go (i + 1)
            else false
        go 0
    let sub s start len = __mimoid_str_sub s start len
    let substring s start len = __mimoid_str_sub s start len
    let toUpper s =
        let n = __mimoid_str_len s
        let rec go i acc =
            if i >= n then acc
            else
                let b = __mimoid_str_at s i
                let b2 = if b >= 97 && b <= 122 then b - 32 else b
                go (i + 1) (__mimoid_str_concat acc (__mimoid_char_to_str b2))
        go 0 ""
    let toLower s =
        let n = __mimoid_str_len s
        let rec go i acc =
            if i >= n then acc
            else
                let b = __mimoid_str_at s i
                let b2 = if b >= 65 && b <= 90 then b + 32 else b
                go (i + 1) (__mimoid_str_concat acc (__mimoid_char_to_str b2))
        go 0 ""
    let isSpaceByte b = b = 32 || b = 9 || b = 10 || b = 13
    let trimStart s =
        let n = __mimoid_str_len s
        let rec findStart i =
            if i < n && isSpaceByte (__mimoid_str_at s i) then findStart (i + 1) else i
        let st = findStart 0
        __mimoid_str_sub s st (n - st)
    let trimEnd s =
        let n = __mimoid_str_len s
        let rec findEnd i =
            if i > 0 && isSpaceByte (__mimoid_str_at s (i - 1)) then findEnd (i - 1) else i
        let en = findEnd n
        __mimoid_str_sub s 0 en
    let trim s = trimEnd (trimStart s)
    let startsWith prefix s =
        let plen = __mimoid_str_len prefix
        let slen = __mimoid_str_len s
        if plen > slen then false
        else __mimoid_str_eq (__mimoid_str_sub s 0 plen) prefix
    let endsWith suffix s =
        let flen = __mimoid_str_len suffix
        let slen = __mimoid_str_len s
        if flen > slen then false
        else __mimoid_str_eq (__mimoid_str_sub s (slen - flen) flen) suffix
    let indexOf (subStr: string) (s: string) =
        let n = __mimoid_str_len s
        let m = __mimoid_str_len subStr
        if m = 0 then 0
        else
            let rec go i =
                if i + m > n then -1
                else if __mimoid_str_eq (__mimoid_str_sub s i m) subStr then i
                else go (i + 1)
            go 0
    let contains (subStr: string) (s: string) = indexOf subStr s >= 0
    let replace (oldS: string) (newS: string) (s: string) =
        let n = __mimoid_str_len s
        let m = __mimoid_str_len oldS
        if m = 0 then s
        else
            let rec go i acc =
                if i + m > n then
                    __mimoid_str_concat acc (__mimoid_str_sub s i (n - i))
                else if __mimoid_str_eq (__mimoid_str_sub s i m) oldS then
                    go (i + m) (__mimoid_str_concat acc newS)
                else
                    go (i + 1) (__mimoid_str_concat acc (__mimoid_char_to_str (__mimoid_str_at s i)))
            go 0 ""
    let split (sep: char) (s: string) =
        let n = __mimoid_str_len s
        let rec go i start acc =
            if i >= n then
                __CoreList.rev (__mimoid_str_sub s start (n - start) :: acc)
            else if __mimoid_str_at s i = __mimoid_char_to_int sep then
                go (i + 1) (i + 1) (__mimoid_str_sub s start (i - start) :: acc)
            else
                go (i + 1) start acc
        __CoreList.toArray (go 0 0 [])
    let toSeq s = __mimoid_cast s
    let ofSeq chars =
        __Sequence.fold (fun acc c -> __mimoid_str_concat acc (__mimoid_char_to_str (__mimoid_char_to_int c))) "" chars

module Map =
    // The pairs of a key and a value in the order of the keys, each key once. The lowering gives
    // the functions that compare keys the first argument `cmp`, which is `compare` for the type
    // of the keys.
    let empty = []
    let isEmpty m = __CoreList.isEmpty m
    let rec tryFind cmp key m =
        match m with
        | [] -> None
        | (k, v) :: tl ->
            let c = cmp key k
            if c = 0 then Some v else if c < 0 then None else tryFind cmp key tl
    let find cmp key m =
        match tryFind cmp key m with
        | Some v -> v
        | None -> __keyNotFound "The given key was not present in the dictionary."
    let containsKey cmp key m =
        match tryFind cmp key m with
        | Some _ -> true
        | None -> false
    let remove cmp key m =
        let rec go before rest =
            match rest with
            | [] -> m
            | (k, v) :: tl ->
                if cmp key k = 0 then __CoreList.__onto before tl else go ((k, v) :: before) tl
        go [] m
    let add cmp key value m =
        let rec go before rest =
            match rest with
            | [] -> __CoreList.__onto before [(key, value)]
            | (k, v) :: tl ->
                let c = cmp key k
                if c > 0 then go ((k, v) :: before) tl
                else if c = 0 then __CoreList.__onto before ((key, value) :: tl)
                else __CoreList.__onto before ((key, value) :: rest)
        go [] m
    let change cmp key f m =
        let cur = tryFind cmp key m
        match f cur with
        | Some v -> add cmp key v m
        | None -> remove cmp key m
    let count m = __CoreList.length m
    let map f m = __CoreList.map (fun (k, v) -> (k, f k v)) m
    let filter pred m = __CoreList.filter (fun (k, v) -> pred k v) m
    let fold f acc m = __CoreList.fold (fun a (k, v) -> f a k v) acc m
    let iter f m = __CoreList.iter (fun (k, v) -> f k v) m
    let exists pred m = __CoreList.exists (fun (k, v) -> pred k v) m
    let forall pred m = __CoreList.forall (fun (k, v) -> pred k v) m
    let tryPick f m = __CoreList.tryPick (fun (k, v) -> f k v) m
    let toList m = m
    let ofList cmp pairs = __CoreList.fold (fun acc (k, v) -> add cmp k v acc) [] pairs
    let toSeq m = __Sequence.delay (fun () -> m)
    let ofSeq cmp pairs = ofList cmp (__Sequence.toList pairs)
    let toArray m = __CoreList.toArray m
    let ofArray cmp arr = ofList cmp (__CoreList.ofArray arr)
    let keys m = __CoreList.map (fun (k, _) -> k) m
    let values m = __CoreList.map (fun (_, v) -> v) m

module Set =
    // The items in order, each once. `cmp` is that of `Map`.
    let empty = []
    let isEmpty s = __CoreList.isEmpty s
    let singleton x = [x]
    let rec contains cmp x s =
        match s with
        | [] -> false
        | y :: tl ->
            let c = cmp x y
            if c = 0 then true else if c < 0 then false else contains cmp x tl
    let add cmp x s =
        let rec go before rest =
            match rest with
            | [] -> __CoreList.__onto before [x]
            | y :: tl ->
                let c = cmp x y
                if c > 0 then go (y :: before) tl
                else if c = 0 then s
                else __CoreList.__onto before (x :: rest)
        go [] s
    let remove cmp x s = __CoreList.filter (fun y -> if cmp x y = 0 then false else true) s
    let union cmp a b = __CoreList.fold (fun acc x -> add cmp x acc) a b
    let unionMany cmp sets = __Sequence.fold (fun acc s -> union cmp acc s) [] sets
    let intersect cmp a b = __CoreList.filter (fun x -> contains cmp x b) a
    let difference cmp a b = __CoreList.filter (fun x -> if contains cmp x b then false else true) a
    let isSubset cmp a b = __CoreList.forall (fun x -> contains cmp x b) a
    let isSuperset cmp a b = isSubset cmp b a
    let count s = __CoreList.length s
    let map cmp f s = __CoreList.fold (fun acc x -> add cmp (f x) acc) [] s
    let filter pred s = __CoreList.filter pred s
    let fold f acc s = __CoreList.fold f acc s
    let iter f s = __CoreList.iter f s
    let exists pred s = __CoreList.exists pred s
    let forall pred s = __CoreList.forall pred s
    let minElement s =
        match s with
        | [] -> __argument "s" "Set contains no elements."
        | x :: _ -> x
    let maxElement s =
        match __CoreList.rev s with
        | [] -> __argument "s" "Set contains no elements."
        | x :: _ -> x
    let toList s = s
    let ofList cmp xs = __CoreList.fold (fun acc x -> add cmp x acc) [] xs
    let toSeq s = __Sequence.__ofSet s
    let ofSeq cmp xs = ofList cmp (__Sequence.toList xs)
    let toArray s = __CoreList.toArray s
    let ofArray cmp arr = ofList cmp (__CoreList.ofArray arr)

module Printf =
    let sprintf s = s
    let printfn s = s

module Async =
    type Async<'T> =
        | AsyncThunk of (unit -> 'T)

    let RunSynchronously a =
        match a with
        | AsyncThunk f -> f ()
    let Return x = AsyncThunk (fun () -> x)
    let Bind a f = AsyncThunk (fun () -> RunSynchronously (f (RunSynchronously a)))
    let Map f a = AsyncThunk (fun () -> f (RunSynchronously a))
    let Ignore a = AsyncThunk (fun () -> let _ = RunSynchronously a in ())
    let Catch a = AsyncThunk (fun () -> Choice1Of2 (RunSynchronously a))
    let Sleep (_ms: int) = AsyncThunk (fun () -> ())
    let Start a = let _ = RunSynchronously a in ()

[<AutoOpen>]
module Builders =
    /// The builder of `seq { ... }`: what its members give computes the items when they are read.
    type SeqBuilder() =
        member _.Yield(x) = [x]
        member _.YieldFrom(xs) = xs
        member _.Combine(a, b) = __Sequence.__andThen a (fun () -> __Sequence.__open b)
        member _.Delay(f) = __Sequence.delay f
        member _.Zero() = []
        member _.For(xs, f) = __Sequence.collect f xs
        member _.While(guard, body) = __Sequence.__while guard body
        member _.TryFinally(body, last) = __Sequence.__tryFinally body last
        member _.TryWith(body, handler) = __Sequence.__tryWith body handler

    /// The builder of the lists and the arrays that are not written as their elements.
    type __ListBuilder() =
        member _.Yield(x) = [x]
        member _.YieldFrom(xs) = __Sequence.toList xs
        member _.Combine(a, b) = __CoreList.append a b
        member _.Delay(f) = f ()
        member _.Zero() = []
        member _.For(xs, f) = __Sequence.__collectToList f xs
        member _.While(guard, body) =
            let rec go acc =
                if guard () then go (__CoreList.append acc (body ()))
                else acc
            go []
        member _.TryFinally(body, last) =
            try body () finally last ()
        member _.TryWith(body, handler) =
            try body () with e -> handler e
        member _.Run(xs) = xs

    type AsyncBuilder() =
        member _.Return(x) = Async.Return x
        member _.ReturnFrom(a) = a
        member _.Bind(a, f) = Async.Bind a f
        member _.Delay(f) = Async.AsyncThunk (fun () -> Async.RunSynchronously (f ()))
        member _.Combine(a, b) =
            Async.AsyncThunk (fun () ->
                let _ = Async.RunSynchronously a
                Async.RunSynchronously b)
        member _.Zero() = Async.Return ()
        member _.For(xs, f) =
            Async.AsyncThunk (fun () ->
                __Sequence.iter (fun x -> let _ = Async.RunSynchronously (f x) in ()) xs)
        member _.While(guard, body) =
            Async.AsyncThunk (fun () ->
                let rec go () =
                    if guard () then
                        let _ = Async.RunSynchronously (body ())
                        go ()
                go ())

    let seq : SeqBuilder = SeqBuilder()
    let __list : __ListBuilder = __ListBuilder()
    let async : AsyncBuilder = AsyncBuilder()
