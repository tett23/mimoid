# ADR 0213: Haskell の文字と文字列のリテラルに、サロゲートを書けるようにする

Status: accepted-pending

## 文脈

`'\xD800'` のような、サロゲートのリテラルを書くと、mimoid はビルドの誤りにする。
GHC では、番号 `55296` の `Char` になる。
[ADR 0100](0100-decode-unicode-decimal-escapes-in-unescape-string.md) の I2 が、サロゲートの番号を誤りにすると決めたためである。

golem の `Golem.Syntax.Chars` は、`c >= '\xD800' && c <= '\xDFFF'` と書いて、サロゲートを調べる（golem `506d9c2a2` の `modules/golem-syntax/src/Golem/Syntax/Chars.hs:26`）。
このモジュールが通らないと、golem-layout の閉包 117 個のうち 27 個が通らない。

この ADR は、0100 の決定のうち、サロゲートを誤りにする部分だけを置き換える。
`0x10FFFF` を超える番号は、GHC も誤りにするので、変えない。

## 調査した事項

mimoid の行番号と結果は、main の `e123a64` のものである。
GHC は 9.10.3 を使った。
調査は 2026-12-23 に、macOS の aarch64 で行った。

### 0100 が誤りにした理由

0100 は、Rust の `char` に入る値だけを受け付けると決めた。
復号の結果を Rust の `String` で返すためである。
`String` は、サロゲートを持てない。
0100 の本文に、Haskell の `Char` がサロゲートを持てないとする記述は無い。

### 「サロゲートで止める」という決定との関係

指示者は 2026-12-22 に、サロゲートに出会ったら実行を止めると決めた。
この決定の対象は、Haskell の値を Emet の値に変える所である。
Haskell の `Char` の値がサロゲートになることは、どの決定も許している。

| 決定 | 書いてあること |
| --- | --- |
| [ADR 0191](0191-stop-on-invalid-characters.md) の文脈 | 「Haskell の `Char` はサロゲートを持てるが、emet の `Char` は持てない」 |
| 0191 の「実装すること」 | Haskell の `chr` には、実行を止める組み込みを使わない。GHC の `chr` がサロゲートを許すためである |
| [ADR 0190](0190-check-the-type-of-haskell-exceptions.md) の「範囲の外の引数」 | `chr` は `0` から `0x10FFFF` までを受け付け、サロゲートも許す |
| `tett23/emet ADR 0153` の「変換の関数」 | `toChar` と `toString` は、サロゲートで止まる。`toText` は止まらず、`U+FFFD` になる |
| `tett23/emet ADR 0153` の I9 の表 | 入力に、Haskell の `'\xD800'`、`'\xDFFF'`、`"a\xD800"` を使う |

最後の行のとおり、emet の試験は、Haskell のサロゲートのリテラルを入力にする。
今の mimoid では、この入力をビルドできない。
したがって、この ADR は「止める」という決定を変えず、その決定の試験を書けるようにする。

### 今の mimoid と GHC

サロゲートの `Char` は、リテラル以外では、今も GHC と同じに動く。
次の式を並べたプログラムを両方で動かし、出力が一致した。

| 式 | 結果 |
| --- | --- |
| `ord (chr 55296)` | `55296` |
| `chr 55296 == succ '\xD7FF'` | `True` |
| `show (chr 55296)` | `'\55296'` |
| `length [chr 0xD7FE .. '\xE001']` | `2052` |

リテラルについての GHC の結果は、次のとおりである。
mimoid は、どの行も `invalid Unicode code point in Haskell escape` の誤りにする。

| 式 | GHC の結果 |
| --- | --- |
| `map fromEnum ['\xD800', '\xDFFF', '\55296', '\o154000']` | `[55296,57343,55296,55296]` |
| `f '\xD800' = 1` のパターン | その文字だけに一致する |
| `map fromEnum ("a\xD800z" :: String)` | `[97,55296,122]` |
| `length ("\xD83D\xDE00" :: String)` | `2`。二つのサロゲートを、一つの文字にまとめない |
| `"a\xD800"` のパターンに `"a\xFFFD"` を渡す | 一致しない |
| `show ("a\xD800\&1" :: String)` | `"a\55296\&1"` |
| `"a\xD800" :: Text` | `"a\65533"`。長さは `2` |
| `Text` の引数を `"a\xD800"` のパターンに照合する | `"a\xFFFD"` に一致する |
| `"\xD800\x141" :: ByteString` | `[0,65]`。番号の下位 8 ビットになる |
| `"a\xD800"#` | ビルドの誤り。`0xFF` までしか書けない |
| `f "a"# = 1` のパターン | ビルドの誤り。`"…"#` はパターンに書けない |
| `'\x110000'` | ビルドの誤り |

### 直す所

復号の関数は `unescape_haskell_string`（`languages/common/src/ir.rs:696`）で、Haskell だけが呼ぶ。
呼ぶのは、`str_lit_text`（`languages/haskell/src/lower.rs:1237`）と `parse_hs_char`（同 `4682`）である。
その後の `str_list` と `str_pat`（同 `1179`、`1433`）は、文字を 1 個ずつ整数に変えるだけである。
`Text` のリテラルだけは、UTF-8 のバイト列をコンパイル時に作る（同 `static_text_lit`、`2839`）。

### 使われかた

golem の全体が固定する外部の 157 パッケージのうち、サロゲートのリテラルを書くのは serialise、text-short、utf8-string の 3 個で、どれも試験の中である。
製品のコードで書くのは、golem-syntax と golem-doc（`src/Golem/Doc/Validate.hs:306`）である。
golem の残りは、`0xD800` を整数で書いて調べるので、今も通る。

## 実装すること

### 1. 復号の結果を、番号の列にする

`unescape_haskell_string` の結果を、`String` から `Vec<u32>` に変える。
数のエスケープは、`0` から `0x10FFFF` までを受け付ける。
それを超える番号は、今と同じ文面の誤りにする。
桁があふれた場合も同じである。

続けて書いた二つのサロゲートは、二つの番号のままにする。

### 2. リテラルの種類ごとの値

| リテラル | サロゲートの扱い |
| --- | --- |
| `Char` | その番号の値 |
| `String` | その番号の要素 |
| `Text` | `U+FFFD` に変える |
| ほかの `IsString` の型 | `String` を `fromString` に渡す |
| `"…"#` | ビルドの誤り |

`"…"#` のほかの行は、式とパターンの両方に当てはめる。
`"…"#` は、GHC ではパターンに書けない。

`Text` の置き換えは、`static_text_lit` がバイト列を作るときに行う。
結果は、`Data.Text.pack` を実行した値と同じになる。
`Data.Text.pack` にリテラルを直接渡す式も、同じ関数を通るので、同じ結果になる。

`"…"#` の誤りの文面は、`primitive string literal must contain only characters <= '\xFF'` とする。
この検査は、`0xFF` を超える文字の全てに行う。
今の mimoid は、GHC が誤りにする `"\x100z"#` を、誤りにせずビルドする。
[ADR 0204](0204-compile-alex-and-happy-output.md) の I6 は、`n` 番目のバイトを `n` 番目の文字の番号とするので、`0xFF` を超える文字は表せない。

### 3. 0100 の決定のうち、置き換える部分

採択のときに、0100 の `Status:` に、次の変更を記録する。

- 「実装すること」の 1 と「アルゴリズム」の、サロゲートを除く部分と、結果の型を `String` とする部分。
- 「実装すること」の 2 の、サロゲートをビルドの誤りにする部分と、`str_lit_text` の結果の型。
- 不変条件の I1 と I2 の、サロゲートの部分と、表の `"\55296"` の行。

### 4. 仕様書

[仕様](../specifications.md)の、Haskell の文字リテラルの項に、2 節の表を書く。

## 実装しないこと

- `Char` を文字列やバイト列に変える関数の変更。
  [ADR 0196](0196-write-haskell-handles-to-their-own-files.md) が、`putStr` などでサロゲートを例外にすると決めている。
- Emet の側へ渡す変換の変更。
  `tett23/emet ADR 0153` のとおり、止まるか `U+FFFD` になる。
- ほかの 5 言語のリテラル。
  `unescape_string` は変えない。
- ソースのファイルに、サロゲートを生のまま書くこと。
  UTF-8 のファイルには書けない。

## 型とデータ構造

```rust
/// The code points of a Haskell literal's text. A surrogate is kept as it is.
pub fn unescape_haskell_string(inner: &str) -> Result<Vec<u32>, String>;
```

`Pat::Str` が持つ文字列も、`Vec<u32>` に変える。
中間表現と、Haskell の `Char` の表現（整数）は変えない。

## 不変条件

- I1: `Char` と `String` のリテラルの要素は、エスケープに書いた番号と同じである。
- I2: `Text` のリテラルは、同じ文字列を実行時に `Data.Text.pack` に渡した値と等しい。
- I3: `0x10FFFF` を超える番号は、ビルドの誤りになる。
- I4: `"…"#` に `0xFF` を超える文字があれば、ビルドの誤りになる。
- I5: サロゲートを含まないリテラルから作る mCore は、`"…"#` の `0xFF` を超える文字を除き、変更の前と同じである。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `map fromEnum ['\xD7FF', '\xD800', '\xDFFF', '\xE000']` | `[55295,55296,57343,57344]` | I1 |
| `'\55296'`、`'\o154000'` | どちらも `55296` | I1 |
| `f '\xD800' = 1; f _ = 0` に `'\xD800'`、`'\xD801'`、`'\xFFFD'` | `1`、`0`、`0` | I1 |
| `map fromEnum ("" :: String)`、`"\xD83D\xDE00"` | `[]`、`[55357,56832]` | I1 |
| パターン `"a\xD800"` に `"a\xD800"`、`"a\xFFFD"` | 一致する、一致しない | I1 |
| `c >= '\xD800' && c <= '\xDFFF'` に `'\xD7FF'`、`'\xD800'`、`'\xDFFF'`、`'\xE000'` | `False`、`True`、`True`、`False` | I1 |
| `("a\xD800" :: Text)`、`T.pack "a\xD800"` と、`s` を引数で受ける `T.pack s` | どれも `"a\65533"` | I2 |
| `Text` のパターン `"a\xD800"` に `"a\xFFFD"` | 一致する | I2 |
| `"\xD800\x141" :: ByteString` | `[0,65]` | I1 |
| `'\x10FFFF'`、`'\x110000'`、`'\99999999999'` | `1114111`、誤り、誤り | I3 |
| `"\xFF"#`、`"\x100"#`、`"\xD800"#` | バイト `255`、誤り、誤り | I4 |

`"\xFF"#` の行は、0204 の実装の後に確かめる。

## 受けいれ条件

- A1: 不変条件の表の結果が、GHC 9.10.3 と一致する。誤りの行は、両方が誤りにする。
- A2: ソースを変えない `Golem.Syntax.Chars` が、`--emit mcor` で通る。
- A3: 0100 の試験のうち、サロゲートの行を書き換えたものと、ほかの既存の試験が通る。
- A4: peg-runtime と peg-grammar の 32 個のモジュールの mCore が、変更の前後で、バイト単位で同じである。

## テスト設計

`languages/common/src/ir.rs` の単体テストの、復号の結果を比べる行を `Vec<u32>` に変える。
`adr0100_i2_reject_out_of_range_and_preserve_three_digit_unescape` と、`languages/haskell/tests/e2e.rs` の `adr0100_i2_haskell_invalid_unicode_escape_rejected` から、サロゲートを誤りとする部分を除く。

`languages/haskell/tests/adr0213.rs` に、次の試験を置く。

- `adr0213_i1_surrogates_keep_their_number`
- `adr0213_i1_surrogate_patterns_match_exactly`
- `adr0213_i2_text_literals_equal_pack`
- `adr0213_i3_numbers_above_the_maximum_are_rejected`
- `adr0213_i4_primitive_strings_reject_wide_characters`

I2 の試験は、リテラルと、引数で受けた文字列の `pack` を、同じプログラムの中で比べる。

## トレードオフ

### 文字列を番号の列で持つ

| 案 | 良い所 | 悪い所 |
| --- | --- | --- |
| 番号の列にする（この案） | どの番号も同じ道を通る | 型が変わるので、呼ぶ所の 2 か所と、その先を書き換える |
| `String` のまま、サロゲートを私用領域の文字に置き換えて運ぶ | 型が変わらない | その私用領域の文字を書いたプログラムが、黙って壊れる |
| `Char` のリテラルだけを直す | 変更が最も小さい | `String` のリテラルが誤りのまま残り、emet の試験を書けない |

### 黙って `U+FFFD` にする `Text`

`Text` のリテラルにサロゲートを書いた誤りに、利用者は気づきにくい。
しかし、GHC も同じ結果にするので、合わせる。

## 参考文献

- [ADR 0100](0100-decode-unicode-decimal-escapes-in-unescape-string.md)
- [ADR 0190](0190-check-the-type-of-haskell-exceptions.md)
- [ADR 0191](0191-stop-on-invalid-characters.md)
- [ADR 0196](0196-write-haskell-handles-to-their-own-files.md)
- [ADR 0204](0204-compile-alex-and-happy-output.md)
- [`tett23/emet ADR 0153`](https://github.com/tett23/emet/blob/main/docs/adr/0153-keep-haskell-types-distinct.md)
- [Haskell 2010 Language Report, 2.6 Character and String Literals](https://www.haskell.org/onlinereport/haskell2010/haskellch2.html)（未取得。値は手元の GHC で確かめた）
