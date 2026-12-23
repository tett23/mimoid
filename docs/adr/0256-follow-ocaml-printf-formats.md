# ADR 0256: OCaml の `Printf` の書式を、OCaml と同じ規則で読んで変換する

Status: accepted-pending {"depends":["docs/adr/0259-stop-on-unsupported-externals.md","docs/adr/0181-match-ghc-floating-point-functions.md"]}

## 文脈

`Printf.sprintf` は、書式の文字列と値から文字列を作る、OCaml の標準の関数である。
[ADR 0064](0064-ocaml-standard-library-from-source-and-local-opens.md) の調査では、選んだライブラリが 1,738 回使っていて、標準ライブラリの名前の中で二番目に多い。

書式の中の `%d` や `%.3f` を、この ADR では「変換」と呼ぶ。
`%.3f` のように、変換は、`%` と文字の間に、フラグ、幅、精度を持てる。

mimoid は、この間の部分を読まずに、誤った文字列を作る。
`Printf.sprintf "%.3f|%g|%h" 1.5 0.1 1.0` は、OCaml では `1.500|0.1|0x1p+0`、mimoid では `46094342186137026563f|4591870180066957722|4607182418800017408` になる。
コンパイルも実行も失敗しないので、利用者は誤りに気づけない。

この ADR は、書式を OCaml と同じ規則で読み、同じ文字列を作る。
作れないものは、誤った文字列を作らずに止める。

## 調査した事項

調査は 2026-12-23 に、macOS の aarch64 で行った。
mimoid は main の `fcb778f` で、行番号もこの版のものである。
OCaml は、同じ版のソース（`c7b6787`）から作った 5.5.2 のバイトコード版である。

### 今の結果

`Printf.sprintf` に、書式を 55 個渡して比べた。
ネイティブと wasm の両方で OCaml と同じになったのは、11 個だけである。
どれも、値をそのまま出す変換で、フラグ、幅、精度を持たない。
残りの 44 個は、どちらのターゲットでも、誤った文字列を返して普通に終わった。

| 式 | OCaml 5.5.2 | mimoid |
| --- | --- | --- |
| `sprintf "%5d\|" 42` | `   42\|` | `42d\|` |
| `sprintf "%05d" 42` | `00042` | `425d` |
| `sprintf "%x" 42` | `2a` | `42` |
| `sprintf "%ld" 42l` | `42` | `42d` |
| `sprintf "%B" true` | `true` | `1` |
| `sprintf "%-6s\|" "a\"b"` | `a"b   \|` | `64313296s\|` |
| `sprintf "%f" 2.5` | `2.500000` | `2` |
| `sprintf "%.2f" 2.5` | `2.50` | `46128119183342305282f` |
| `sprintf "%g" 2.5` | `2.5` | `4612811918334230528` |
| `sprintf "%t" (fun () -> "T")` | `T` | ネイティブは `4302974648`、wasm は `-4294967296` |
| `let f x = sprintf "%f" x` に `2.5` | `2.500000` | `4612811918334230528` |

値の数が変換より少ない式は、実行の途中で落ちる。
`List.map (Printf.sprintf "%d") [1; 2]` を連結するプログラムは、OCaml では `1,2`、mimoid のネイティブでは出力なしの `138`（`SIGBUS`）、wasm では `table index is out of bounds` になる。

### 原因

原因は、書式を変換する関数 `lower_ocaml_printf_fmt`（`languages/ocaml/src/lower.rs:5796-5841`）にある。

- `%` の次の 1 文字だけを変換の種類として読む。`%.3f` では `.` を種類とし、残りの `3f` を、そのままの文字として出す。
- `s`、`b`、`c`、`f` のほかの種類は、全て整数として出す。小数は、内部のビットの並びが整数として出る。
- `%f` は、小数点より下を捨てて出す。小数と分かるのは、式の形から小数と判断できた値だけで、関数の引数などは整数として出る。
- 値の数が変換の数より少ないと、足りない変換を黙って捨てる。`Printf.sprintf "%d"` は関数ではなく文字列になり、関数として呼ぶと落ちる。

`Printf` と `Format` の書式の関数は、全てこの関数を使う（`languages/ocaml/src/lower.rs:3640-3742`）。

この照合は、[ADR 0064](0064-ocaml-standard-library-from-source-and-local-opens.md) が残すと決めたものである。
OCaml の実装は `CamlinternalFormat` にあり、その文法を mimoid が読めないためである。
0064 も [ADR 0089](0089-ocaml-format-stdlib-and-optcomp-boundary.md) も、読めない変換をどうするかは決めていない。
したがって、この不具合は、今ある決定では直せない。

### OCaml の規則

OCaml のコンパイラは、書式をコンパイルの時に調べ、誤った書式を拒む。
`%05s`、`%+s`、`%.3s`、`%-08d`、`%5c`、`%q` は、`invalid format` のエラーになった。

整数の変換は、C の書式に似ているが、次の点が違う（`stdlib/camlinternalFormat.ml`）。

- `%#d` は、3 桁ごとに `_` を入れる。`1234567` は `1_234_567` になる。
- `%*d` に負の幅を渡すと、左に寄せる。
- `%08.3f` と `%08d` は、符号の後に `0` を入れる。

小数の変換は、`%f`、`%e`、`%g` では C の `printf` と同じ値になる。
`%F` は、OCaml の小数のリテラルとして読める形にし、`3.` や `infinity` を出す。
`%h` は、16 進の形にする。

## 実装すること

### 1. 書式の読みかた

`lower_ocaml_printf_fmt` を、書式を部品の列に分ける段と、部品を下ろす段に分ける。
読みかたは、OCaml 5.5.2 の `fmt_ebb_of_string` の、`legacy_behavior` を使わない場合に合わせる。

OCaml が拒む書式は、mimoid もコンパイルのエラーにする。
文面は `` <ファイル>:<行>:<列>: invalid format `<書式>` `` とする。

### 2. 変換の種類

次の変換に、フラグ、幅、精度、`*` を、OCaml が許す組み合わせの全てで付けられるようにする。

| 変換 | 段 |
| --- | --- |
| `%d`、`%i`、`%u`、`%x`、`%X`、`%o` と、`l`、`n`、`L` を付けたもの | 1 |
| `%s`、`%S`、`%c`、`%C`、`%b`、`%B` | 1 |
| `%a`、`%t` | 1 |
| `%%`、`%@`、`%!`、`%,` | 1 |
| `%f`、`%F`、`%e`、`%E`、`%g`、`%G`、`%h`、`%H` | 2 |
| `%(…%)`、`%{…%}` と、読み込み用の変換（`%[`、`%r` など） | 作らない |

「作らない」の変換と、段 2 の前の小数の変換は、[ADR 0259](0259-stop-on-unsupported-externals.md) の捕まえられない失敗にする。
文面は `` unsupported format `<変換>` in `<関数>` `` とする。
書式を含む式を実行したときにだけ止まるので、使わない関数が持っていても、コンパイルできる。
このため、この ADR は 0259 の後に実装する。

整数の幅は、mimoid の OCaml の `int` に合わせて 64 ビットのままにする。
`%u` と `%x` に負の数を渡した結果は、63 ビットの OCaml と違う。
この違いは、`int` の幅の違いであり、書式では直さない。

### 3. 値の渡しかた

値は、書いた順に一度だけ計算し、変換の種類で扱いを決める。
`%f` に渡した値は、式の形によらず小数として扱う。

値の数が足りないときは、残りの値を受け取る関数を作る。
`List.map (Printf.sprintf "%d") [1; 2]` は、`["1"; "2"]` になる。
`Printf.printf` と `Printf.fprintf` も同じで、全ての値がそろってから書く。

値が多いときは、作った結果に、残りの値を渡す。
`Printf.ksprintf` に渡した関数が、さらに関数を返す場合である。

`%a` と `%t` は、`sprintf`、`ksprintf` では値を文字列で受け取り、`printf`、`fprintf`、`bprintf` では出力先を渡して呼ぶ。
`Format.asprintf` と `Format.kasprintf` の `%a` と `%t` は、文字列に書く出力先を渡す必要がある。
今の最小の実装はそれを作れないので、「作らない」の変換と同じに扱う。

### 4. 変換を行う関数

幅、精度、符号の処理は、OCaml で書いた内部のモジュール `Mimoid_printf` に置く。
`Format` の最小の実装（`languages/ocaml/src/stdlib.rs` の `FORMAT_ML`）と同じく、実行ファイルに埋め込み、使うプログラムだけに入れる。
内容は、`stdlib/camlinternalFormat.ml` の `fix_padding`、`fix_int_precision`、`transform_int_alt`、`string_to_caml_string`、`format_caml_char`、`convert_float` を写す。
写した元とライセンスは、`languages/ocaml/lib/NOTICE` に書く。

### 5. 小数

小数は、ビットの並びから仮数と指数を取り出し、正確な 10 進の値を求めてから、指定の桁に丸める。
真ん中の値は、偶数に丸める。
`%.0f` に `0.5` を渡すと `0`、`1.5` を渡すと `2` になる。

正確な値は、大きい整数を配列で持って求める。
C の `printf` を呼ぶ方法は、wasm に無いので使わない。

ビットの並びは、[ADR 0181](0181-match-ghc-floating-point-functions.md) の `FloatToBits` で得る。
そのため、段 2 は、0181 のこの部分が main に入った後に実装する。

`string_of_float` が使う `caml_format_float` と、`%h` が使う `caml_hexstring_of_float` も、同じ関数で作る。
この二つを表に足すことは、[ADR 0064](0064-ocaml-standard-library-from-source-and-local-opens.md) の範囲である。

### 6. `Format`

`Format` の書式では、`@` で始まる指示も、そのままの文字として出ている。
`Format.printf "a@.b@."` は、OCaml では 2 行、mimoid では `a@.b@.` になる。

次の四つは、折り返しの計算が要らないので、段 1 で直す。

| 指示 | 結果 |
| --- | --- |
| `@.` | 改行 |
| `@\n` | 改行 |
| `@?` | 何も出さない |
| `@@` | `@` |

改行の位置をそろえる範囲である箱（`@[`、`@]`）と、折り返せる位置（`@,`、`@ `、`@;` など）を含む書式は、「作らない」の変換と同じく、実行したときに止める。
折り返すかどうかは、それまでに書いた長さで決まり、今の最小の実装はそれを持たないためである。

### 7. 前の ADR との関係

| ADR | 部分 | 関係 |
| --- | --- | --- |
| [ADR 0064](0064-ocaml-standard-library-from-source-and-local-opens.md) | `Printf` と `Format` の書式の関数を、名前の照合で下ろすこと | 補う。照合は残し、書式の読みかたと変換を決める |
| [ADR 0089](0089-ocaml-format-stdlib-and-optcomp-boundary.md) | `Format` の書式を `Printf` と同じ組み込みで展開すること | 補う。作れない指示を、文字として出さずに止める |

この ADR を採択するときに、ステータスの行へ関係を書く。

### 8. 文書

[仕様](../specifications.md)の、`Printf` と `Format` の書式の関数の説明に、変換の表と、作れないものの扱いを書く。

## 実装しないこと

- 実行の時に決まる書式。今と同じく、コンパイルのエラーになる。
- `Format` の箱と折り返しの計算。
- `Scanf`。
- `Printf.eprintf` と `Format.eprintf` が、標準エラー出力ではなく標準出力に書くこと。書式ではなく、出力先の不具合である。
- `CamlinternalFormat` の全体を元のソースから下ろすこと。

## 型とデータ構造

```rust
// languages/ocaml/src/printf.rs
/// 書式の部品。`Lit` は、続く文字をまとめたものである。
enum FormatPart {
    Lit(String),
    Conv(Conversion),
    /// `Format` の `@.` と `@\n`。
    Newline,
    /// 止める変換か指示。文字列は、文面に入れる元の形である。
    Unsupported(String),
}

struct Conversion {
    kind: ConversionKind, // Int、Str、CamlStr、Char、CamlChar、Bool、Float、Custom、Continuation
    padding: Padding,     // None、Literal { side, width }、Argument { side }
    precision: Precision, // None、Literal(usize)、Argument
    sign: Sign,           // Minus、Plus、Space
    alternate: bool,      // `#`
}
```

一つの変換が受け取る値の数は、種類で決まる。
`Custom`（`%a`）は 2 個、ほかは 1 個で、`*` の幅と精度が、それぞれ 1 個を足す。

## 不変条件

- `I1`: OCaml が受け付け、この ADR が作ると決めた変換だけの書式では、結果が OCaml 5.5.2 と同じである。`int` の幅の違いによるものは除く。
- `I2`: 作らない変換か指示を含む書式を実行すると、名前の文面で止まり、文字列を返さない。実行しなければ、ほかの計算を変えない。
- `I3`: OCaml が拒む書式は、コンパイルのエラーになる。
- `I4`: 値は、足りないときも多いときも、書いた順に一度ずつ計算する。値が足りない書式の結果は、残りの値を受け取る関数である。
- `I5`: 小数の変換の結果は、どのターゲットでも同じである。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `sprintf ""`、`sprintf "%%"`、`sprintf "%@"` | 空、`%`、`@` | `I1` |
| `sprintf "%5d\|" 42`、`"%-5d\|"`、`"%05d"`、`"%+d"`、`"% d"` | `   42\|`、`42   \|`、`00042`、`+42`、` 42` | `I1` |
| `sprintf "%2d" 42`、`"%2d" 123`（幅ちょうどと、一つあふれる） | `42`、`123` | `I1` |
| `sprintf "%08d" (-42)`、`"%.10d" (-42)`、`"%#08x" 255` | `-0000042`、`-0000000042`、`0x0000ff` | `I1` |
| `sprintf "%*d\|" (-5) 42`、`"%#d" 1234567` | `42   \|`、`1_234_567` | `I1` |
| `sprintf "%S" "a\"b"`、`"%C" '\n'` | `"a\"b"`、`'\n'` | `I1` |
| `sprintf "%.3f\|%g\|%h" 1.5 0.1 1.0` | `1.500\|0.1\|0x1p+0` | `I1`、`I5` |
| `sprintf "%.0f"` に `0.5`、`1.5`、`2.5` | `0`、`2`、`2` | `I1`、`I5` |
| `sprintf "%f"` に `-0.0`、`infinity`、`nan` | `-0.000000`、`inf`、`nan` | `I1`、`I5` |
| `sprintf "%F"` に `3.`、`infinity` | `3.`、`infinity` | `I1`、`I5` |
| `sprintf "%e" 5e-324`、`"%h" 5e-324` | `4.940656e-324`、`0x0.0000000000001p-1022` | `I1`、`I5` |
| `let f x = sprintf "%f" x` に `2.5` | `2.500000` | `I1` |
| `List.map (sprintf "%d") [1; 2]` | `["1"; "2"]` | `I4` |
| `sprintf "%(%d%)" "%d!" 3` を、`try … with _` の中で実行する | 文面で止まる | `I2` |
| `Format.printf "@[%d@]" 1` を、呼ばない関数に書く | 今と同じ出力 | `I2` |
| `sprintf "%05s" "ab"`、`sprintf "%q" 1`、`sprintf "%5"` | `invalid format` のエラー | `I3` |

## 受けいれ条件

- `A1`: 境界の表の各行のテストが、ネイティブと wasm で通る。小数の行は、段 2 で確かめる。
- `A2`: 種類、フラグ、幅、精度の全ての組み合わせで作った書式の結果が、OCaml 5.5.2 で作った表と同じである。OCaml が拒む組み合わせは、mimoid も拒む。
- `A3`: シード値を固定して作った 2,000 個の `Float64` で、`%.17g`、`%.3f`、`%e`、`%h` の結果が、OCaml 5.5.2 で作った表と同じである。
- `A4`: 今ある OCaml のテストが通る。

## テスト設計

- OCaml 5.5.2 で期待する値を作るスクリプトを `scripts/` に置き、結果を `languages/ocaml/tests/data/` に置く。CI では OCaml を動かさない。
- `languages/ocaml/tests/adr0256.rs` に、境界の表の行ごとのテストと、`A2`、`A3` の表のテストを書く。名前は `adr0256_i1_integer_padding_matches_ocaml` のように付ける。
- `A3` は、全ての値を一つのプログラムの入力にして、プロセスを起動する回数を減らす。

## トレードオフ

読めない変換を、コンパイルのエラーにする案は採らない。
OCaml では正しい書式なので、使わない関数にあるだけで、ライブラリの全体を作れなくなる。
[ADR 0107](0107-ocaml-koka-external-decl-lowering.md) が、実装の無い宣言を呼ぶまで止めないと決めたことにも合わせる。

`CamlinternalFormat` を元のソースから下ろす案は、規則の写し間違いが起きない。
しかし、GADT と `Obj` を使う約 3,000 行のモジュールで、今の文法では読めない。
実行の時に決まる書式も扱えるようになるので、文法が広がった後に改めて考える。

小数の変換だけを先に直し、残りを今のままにする案は採らない。
幅や値の不足による誤りは、小数と同じ関数で起き、同じように黙って誤る。

正確な 10 進の値を求める方法は、指数の大きい値で遅い。
`1e300` を `%f` で書くと、300 桁の整数を扱う。
よく使う大きさの値では、整数の桁が少ないので、差は小さいと見込む（推測）。

段 2 の前は、今 `%f` で動いているように見えるプログラムも止まる。
小数点より下を捨てた結果は誤りなので、止めるほうを選ぶ。

## 参考文献

- [ADR 0064](0064-ocaml-standard-library-from-source-and-local-opens.md)
- [ADR 0089](0089-ocaml-format-stdlib-and-optcomp-boundary.md)
- [ADR 0107](0107-ocaml-koka-external-decl-lowering.md)
- [ADR 0181](0181-match-ghc-floating-point-functions.md)
- [ADR 0259](0259-stop-on-unsupported-externals.md)
- [ocaml/ocaml `c7b6787` の `stdlib/camlinternalFormat.ml`](https://github.com/ocaml/ocaml/blob/c7b6787eb4c2b4a89e2c190e7ffdfa25082d1a6d/stdlib/camlinternalFormat.ml)
- [ocaml/ocaml `c7b6787` の `stdlib/printf.mli`](https://github.com/ocaml/ocaml/blob/c7b6787eb4c2b4a89e2c190e7ffdfa25082d1a6d/stdlib/printf.mli)
