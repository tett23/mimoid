# ADR 0100: Haskell リテラルで Unicode 10 進エスケープを復号する

Status: superseded [{"part":"実装すること 1 とアルゴリズムの、サロゲートを除く部分と、結果の型を `String` とする部分","by":["docs/adr/0213-keep-surrogates-in-haskell-literals.md"],"kind":"replace"},{"part":"実装すること 2 の、サロゲートをビルドの誤りにする部分と、`str_lit_text` の結果の型","by":["docs/adr/0213-keep-surrogates-in-haskell-literals.md"],"kind":"replace"},{"part":"不変条件の I1 と I2 の、サロゲートの部分と、表の `\"\\55296\"` の行","by":["docs/adr/0213-keep-surrogates-in-haskell-literals.md"],"kind":"replace"}]

## 文脈

[tett23/emet ADR 0071](https://github.com/tett23/emet/blob/main/docs/adr/0071-embed-the-parser-compiled-by-mimoid.md)において、`peg-hs` が `grammar/Emet.hpeg` から生成したパーサーを `mimoid-hs` で MCOR 化してネイティブ静的ライブラリへコンパイルしたところ、`tests/fixtures/adr0063/sources/` の 11 ファイルで `libpeghs` と CST が一致しない不具合が発生した。
問題の入力である `1f3abd39cb3ab33a.emet`（`_std :: (path :: String) -> <File path> Bool`）を解析した際、`libpeghs` は `DepFun` 内に `MultLit` ノードを作らない一方、組み込みパーサーは文字位置 `9`（`"path"` の直前）に幅 `0` の空ノード `MultLit`（`9..9`）を生成した。

この不一致の原因は、`grammar/Emet.hpeg`（392 行目）の `MultLit <- '0' / '1' / 'ω' / ('w' !IdentCont)` に対して `peg-hs gen` が出力した `peg'rule'MultLit` にある。
`peg'rule'MultLit` の 3 番目の選択肢は `PegRt.lit "\969" "'\969'"` を含み、Haskell 98 の 10 進文字エスケープ `\969` によって Unicode 文字 `'ω'`（`U+03C9`）を表している。
しかし `mimoid-hs` は `"\969"` を `unescape_string` で復号する際、`full.parse::<u8>()` が `969` でオーバーフローして文字を黙って捨て、空文字列 `""`（`StrLit("")`）を生成していた。
空文字列に対する `PegRt.lit ""` は入力を 0 バイトしか消費せず任意の位置で必ず成功するため、`DepFun` の `(MultLit SpN)?` の位置で空一致が発生した。

そこで本 ADR は、`languages/common/src/ir.rs` と `languages/haskell/src/lower.rs` における文字列および文字リテラルのエスケープ復号を修正し、他言語の 3 桁バイトエスケープ互換を保ったまま Haskell 98 準拠の可変長 Unicode 10 進エスケープおよび関連エスケープを復号する設計を定める。

## 調査した事項

`languages/common/src/ir.rs`（415–449 行目）の `unescape_string` を調べ、以下の実装上の挙動を確認した。

- 434–440 行目の `Some(d) if d.is_ascii_digit()` 分岐は、`chars.by_ref().take(2).collect()` で数字かどうかにかかわらず後続 2 文字を無条件に消費し、`format!("{d}{rest}").parse::<u8>()` で 8 ビット符号なし整数として解析する（そのため `256` 以上の値、たとえば `\969` は `u8` に収まらず `Err` となり、そのエスケープ全体が出力から脱落する）。
- 427 行目の `Some('0') => out.push('\0')` が 434 行目の数値分岐より前に置かれているため、`\0` に続けて数字を書いた `\010` や `\0969` は `\0` と残りの文字列 `"10"` に分断される。
- 441 行目の `Some(other) => out.push(other)` は未対応のエスケープ文字をそのまま出力するため、Haskell の空エスケープ `\&` が空文字列ではなく `'&'` に化ける。
- 428–433 行目の `Some('x')` 分岐も 2 桁の 16 進数と `u8::from_str_radix` のみに制限されており、Haskell の可変長 16 進エスケープ（例 `\x03c9`）や 8 進エスケープ `\o` に対応していない。

次に、`languages/haskell/src/lower.rs` および `languages/haskell/grammar/Haskell.hpeg` におけるリテラル処理を調べた。

- `languages/haskell/src/lower.rs` では、文字列リテラルを復号する `str_lit_text`（333–340 行目、呼び出し元は 1335 行目と 1961 行目）および文字リテラルを復号する `parse_hs_char`（2570–2579 行目、呼び出し元は 1332 行目と 1958 行目）の双方が `unescape_string(inner)` を呼んでおり、`PegRt.lit "\969" "'\969'"` の両方のリテラルがいずれも影響を受ける。
- `str_lit_text` と `parse_hs_char` の 4 つの呼び出し元はいずれも `Result<_, String>`（`R<_>`）を返す関数の中にあり、復号エラーをコンパイルエラーとして返却できる。
- `languages/haskell/grammar/Haskell.hpeg`（409–411 行目）の `CharTok` と `StrTok` は、すでに可変長の 10 進エスケープ `[0-9]+`、空エスケープ `\&`、可変長の 16 進エスケープ `'x' HexDigit+`、可変長の 8 進エスケープ `'o' OctDigit+`、制御エスケープ `[abfnrtv\\"'&]`、および文字列ギャップ `\\ [ \t\r\n]+ \\` を字句として受理している。

さらに、他 5 言語の `unescape_string` 呼び出し箇所を調べ、言語ごとの仕様差を確認した。

- `languages/ocaml/src/lower.rs`（5411、5425 行目）、`languages/koka/src/lower.rs`（3141、3153 行目）、`languages/scala3/src/lower.rs`（5928、7614、7626 行目）、`languages/fsharp/src/lower.rs`（5306、5323 行目）、および `languages/idris2/src/lower.rs`（4079、4181 行目）が `unescape_string` を共有している。
- 特に `languages/ocaml/tests/adr0059.rs`（85 行目）は `"\xe0-\233"` を、`languages/ocaml/tests/adr0064.rs`（204 行目）は `'\\000'` を検証しており、OCaml の `\ddd`（ちょうど 3 桁の 10 進バイトエスケープ `000..=255`、たとえば `"\0001"` は NUL バイトと文字 `'1'`）と桁数の無制限読み取りは両立しない。

## 実装すること

### 1. Haskell 専用復号関数 `unescape_haskell_string` の追加

`languages/common/src/ir.rs` に `pub fn unescape_haskell_string(inner: &str) -> Result<String, String>` を追加し、Haskell 98 / 2010（第 2.6 節）に準拠したエスケープ復号を実装する。
数値エスケープの復号では `u8` を使わず `u32` で符号位置を読み取り、`char::from_u32` で有効な Unicode スカラー値（`0..=0x10FFFF`、サロゲート `0xD800..=0xDFFF` を除く）へ変換する。

### 2. Haskell フロントエンドの切り替えとエラー伝播

`languages/haskell/src/lower.rs` の `str_lit_text`（333–340 行目）および `parse_hs_char`（2570–2579 行目）を `R<String>` および `R<i64>` 返しへ改め、内部の呼び出しを `unescape_string` から `unescape_haskell_string` へ切り替える。
特に `parse_hs_char` は、`unescape_haskell_string(inner)?` が返した文字列の文字数（`chars().count()`）がちょうど `1` 文字である場合のみ `Ok(ch as i64)` を返し、`0` 文字（例: `'\&'`）や `2` 文字以上の場合は `"invalid Haskell character literal"` で始まる `Err` を返す。
呼び出し元の 1332 行目、1335 行目、1958 行目、および 1961 行目では `?` 演算子でエラーを伝播させ、不正な符号位置（`> 1114111` やサロゲート）および不正な文字リテラルを黙ってドロップせず明示的なコンパイルエラーとして報告する。

### 3. 既存 `unescape_string` における他言語の 3 桁互換維持

既存の `unescape_string`（`languages/common/src/ir.rs` 415–449 行目）は、OCaml を含む非 Haskell 5 言語の 3 桁 10 進バイトエスケープ（`0..=255`）互換を完全に保つため一切変更せずそのまま維持する（`peekable` への書き換えも行わない）。

## 実装しないこと

- `languages/ocaml`、`languages/koka`、`languages/scala3`、`languages/fsharp`、`languages/idris2` の各文字列および文字リテラル仕様（`\ddd` の 3 桁制限、`\u{...}` 構文など）の拡張は行わない。
- Haskell の ASCII 制御名エスケープ（`\NUL`、`\SOH`、`\DEL` 等）およびキャレット記法（`\^A` 等）の実装は、`Emet.hpeg` や `peg-hs` 生成コードで用いられないため本 ADR の範囲外とする。

## アルゴリズム

`unescape_haskell_string(inner: &str) -> Result<String, String>` は `inner.chars().peekable()` を走査し、バックスラッシュ `\` に続く文字によって次のように分岐する。

1. `n`、`r`、`t`、`a`、`b`、`f`、`v`、`\`、`"`、`'` であれば、対応する単一文字（それぞれ `\n`、`\r`、`\t`、`\x07`、`\x08`、`\x0C`、`\x0B`、`\`、`"`、`'`）を出力へ追加する。
2. `&`（空エスケープ `\&`）であれば、何も出力せず次の文字へ進む。
3. 空白文字（`' '`、`'\t'`、`'\r'`、`'\n'`）であれば、連続する空白文字を読み飛ばしたうえで終端の `\` を消費し、文字列ギャップとして 0 文字を出力する（終端 `\` が無ければエラーを返す）。
4. ASCII 10 進数字（`'0'..='9'`）であれば、`Some('0')` を特別扱いせず、`peek()` が ASCII 10 進数字である限り連続する桁をすべて消費して基数 10 で `u32` を組み立てる（例: `\0` は `0`、`\969` は `969`、`\1114111` は `1114111`）。
5. `'x'` であれば後続の連続する 16 進数字を、`o` であれば後続の連続する 8 進数字を可変長で消費し、それぞれ基数 16 または 8 で `u32` を組み立てる（桁が 0 個であれば `"invalid Haskell escape sequence"` で始まる `Err` を返す）。
6. 4 および 5 で得た `u32` 値 `code`（乗算や加算で `u32` オーバーフローした場合を含む）について `char::from_u32(code)` を評価し、`Some(ch)` であれば `out.push(ch)`、`None` またはオーバーフローであれば `"invalid Unicode code point in Haskell escape"` で始まる `Err` を返す。
7. 上記 1〜6 に該当しない文字 `Some(other)` またはバックスラッシュ直後の文字列終端 `None` であれば、不正なエスケープとして `"invalid Haskell escape sequence"` で始まる `Err` を返す。

## 不変条件

- I1: `unescape_haskell_string` は `0` 以上 `1114111` 以下（サロゲート `0xD800..=0xDFFF` を除く）の任意の可変長 10 進エスケープ `\<digits>` を対応する単一の Unicode スカラー値 `char::from_u32(v)` へ復号し、直後の非数字文字または `\&` を消費せずそのまま保持する。
- I2: `unescape_haskell_string` は `1114111` を超える 10 進エスケープ、サロゲート符号位置、未知のエスケープ文字、および末尾の単独 `\` に対して `Err` を返し、`parse_hs_char` は復号結果が 1 文字でない文字リテラル（`'\&'` 等）に対して `Err` を返し、かつ既存の `unescape_string` を用いる他言語の 3 桁 10 進エスケープ（`\000`、`\233` 等）は変化しない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `""`（空文字列） | `Ok("")` | I1 |
| `"\0"` | `Ok("\u{0}")` | I1 |
| `"\255"` | `Ok("\u{ff}")`（`'ÿ'`） | I1 |
| `"\256"` | `Ok("\u{100}")`（`'Ā'`） | I1 |
| `"\969"` | `Ok("\u{3c9}")`（`'ω'`） | I1 |
| `"\969\&1"` | `Ok("ω1")` | I1 |
| `"\1114111"` | `Ok("\u{10ffff}")` | I1 |
| `"\1114112"`（`> 1114111`） | `Err("invalid Unicode code point in Haskell escape...")` | I2 |
| `"\55296"`（サロゲート `0xD800`） | `Err("invalid Unicode code point in Haskell escape...")` | I2 |
| `"\q"` / 末尾 `"\\"` | `Err("invalid Haskell escape sequence...")` | I2 |
| `parse_hs_char("'\\&'")` | `Err("invalid Haskell character literal...")` | I2 |
| OCaml `unescape_string("\\2331")` | `"\u{e9}1"`（3 桁までで区切る） | I2 |

## 受けいれ条件

- A1: リポジトリルート、および独立ワークスペースである `languages/common`、`languages/haskell`（`mimoid-hs`）、`languages/ocaml` の各ディレクトリでそれぞれ `cargo test --locked --all-targets` が通過する。
- A2: `PegRt.lit "\969" "'\969'"` を模した Haskell コードを `mimoid-hs` でコンパイルして実行したとき、入力 `"ω"` に一致し、かつ入力 `"x"` に対して空文字一致を起こさない。

## テスト設計

- `languages/common/src/ir.rs` の単体テストとして、境界表の各入力を直接検証する `adr0100_i1_decode_haskell_variable_decimal_escapes` および `adr0100_i2_reject_out_of_range_and_preserve_three_digit_unescape` を追加する。
- `languages/haskell/tests/e2e.rs` に、Haskell の文字列リテラル `"\969"`、`"\1114111"`、`"\969\&1"`、および文字リテラル `'\969'` の評価結果とマッチ判定を検証する `adr0100_i1_a2_haskell_unicode_decimal_literal_roundtrip` を追加する。
- `languages/haskell/tests/e2e.rs` に、不正エスケープ `"\1114112"` および空文字リテラル `'\&'` が `mimoid-hs` の降下段階で `Err` になることを検証する `adr0100_i2_haskell_invalid_unicode_escape_rejected` を追加する。

## トレードオフ

`unescape_string` の桁数上限を一律に無制限へ広げると、OCaml の `"\0001"`（NUL + `'1'`）や `"\2331"` のような 3 桁固定バイトエスケープの文法と衝突する。
そこで Haskell 向けに `unescape_haskell_string` を分離する方針を採った。
関数が一つ増えるものの、各言語の字句規約を単一関数へ混在させずに済み、他言語への退行リスクをゼロに保てる。

## 参考文献

- [tett23/emet ADR 0071](https://github.com/tett23/emet/blob/main/docs/adr/0071-embed-the-parser-compiled-by-mimoid.md)
- `mimoid` `languages/common/src/ir.rs`（415–449 行目 `unescape_string`）
- `mimoid` `languages/haskell/src/lower.rs`（333–340 行目 `str_lit_text`、2570–2579 行目 `parse_hs_char`）
- `mimoid` `languages/haskell/grammar/Haskell.hpeg`（409–411 行目 `CharTok` と `StrTok`）
- Haskell 2010 Language Report, Section 2.6 Character and String Literals
