# ADR 0077: Koka の暗黙ブロックを明示の `}` で閉じる構文規則

Status: accepted

## 文脈

Koka のレイアウト規則では、字下げによって暗黙に開いたブロック（`{` を書かずに改行後の深い字下げで始めたブロック）を、後続の行末や同じ行末で明示の閉じ波括弧 `}` によって閉じることができる。
実際、本家 `koka-lang/koka` の標準ライブラリ `lib/std/time/ut1.kk`（491-551 行、563-1117 行、1121-1160 行）では、`once` に続けて字下げした式を書き、末尾を `)}` で閉じている。
mimoid の `koka-lang/koka` 全 81 ファイル構文検査でも、他の 80 ファイルがすべて構文解析に通る一方、`ut1.kk` だけはこの明示の `}` が原因で構文エラーになる。

この ADR では、`Koka.hpeg` の暗黙ブロック `BlockI` が、字下げの戻り（`ImplEnd`）だけでなく明示の `RBrace`（`}`）でも閉じられるように規則を定める。

## 調査した事項

`tett23/mimoid`（`1c161dc`）の Koka 文法と本家 `koka-lang/koka`（`6ae3355`）のレイアウト処理を調べた。
`languages/koka/grammar/Koka.hpeg`（303-311 行と 620-629 行）は、`Block` を `LBraceE(n) BlockE(_col) / LBraceI(n) BlockI(_col)` に分け、`BlockI(m) <- Statements(m) ImplEnd(m)` の終端として `ImplEnd(m) <- &(NLWs &{ _col < m }) / &EndWs` だけを許す。
そのため、字下げで開いた `once` の後ろの `)}`（551 行、1117 行、1160 行）のように `NLWs` が無く同じ行に `}` が現れると、`ImplEnd` が一致せず `BlockI` を閉じられない。

一方、本家の `src/Syntax/Layout.hs`（254-266 行）を調べた。
254 行では、改行後で字下げが `layoutCol` 未満かつ `layoutLex` が暗黙の `{`（`LexInsLCurly`）のとき、まず暗黙の `}`（`LexInsRCurly`）を補う。
これに対し、同じ行や `layoutCol` 以上の列で明示の `}`（`isCloseBrace lex`）が現れた場合は、262 行がスタック先頭のレイアウト（暗黙の `{` を含む）を 1 段ポップしてその `}` を消費する。
実際に `ut1.kk` の 3 か所の `)}` を `)` に変えた仮ファイルでは、`mimoid-koka --dump-cst` が 1160 行全体をエラーなく受理することを確かめた。

## 実装すること

`languages/koka/grammar/Koka.hpeg`（310 行）の `BlockI` を次のように改める。

```peg
BlockI(m :: Int) :: ()
BlockI <- Statements(m) (ImplEnd(m) / RBrace)
```

この順序付き選択では、外側の明示ブロックの終端行のように `}` が改行後に `m` より浅い列に置かれた場合、先頭の `ImplEnd(m)` が先読みで一致して `}` を消費せずに残すため、外側の `BlockE` が自身の `RBrace` として `}` を受け取れる。
それに対して、`ut1.kk` の `once\n  ... )}` のように改行せずに同じ行または深い字下げ位置に `}` が置かれた場合は、`ImplEnd(m)` が失敗したあと `RBrace` が `}` を消費して内側の `BlockI` を閉じる。

## 実装しないこと

- 逆の混在（明示の `{` を字下げ戻りだけの `ImplEnd` で閉じること）の許可。これは本家 `Syntax/Layout.hs`（285 行）でもエラーにしている。
- `ut1.kk` の `languages/koka/src/stdlib.rs` への埋め込み追加（`ut1.kk` は `std/text/regex` 等の未実装モジュールを前提とするため、本 ADR では構文解析の受理までを対象とする）。

## 不変条件

- `I1`: 暗黙に字下げで開いたブロックの末尾を同じ行または深い列の明示の `}` で閉じたプログラムが構文解析に通り、実行結果も正しく下がる。
- `I2`: 外側の明示 `{ ... }` の中に暗黙ブロックがあり、外側の閉じ `}` が浅い列の次行にある場合は、内側の暗黙ブロックが `}` を横取りせず外側が正しく閉じる。
- `I3`: 明示の `{` で開いたブロックを `}` 無しの字下げ戻りだけで閉じるプログラムは引き続き構文エラーになる。
- `I4`: `koka-lang/koka` の `lib/std/time/ut1.kk` を含む全 81 ファイルと既存の `adr0060` 構文テストがすべて通る。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 暗黙ブロックの `fun id(x) x` のような束縛 `val a = with-wrap\n  1 }` を出力 | 構文解析とコンパイルに通り `1` が出力される | `I1` |
| `fn() {\n  val a = with-wrap\n    2\n  a }`（内側が浅い次行 `}` の外） | 内側が `}` を奪わず `2` が出力される | `I2` |
| `fun f() {\n  1\nfun main() ()`（明示 `{` の閉じ忘れ） | 構文エラーで落ちる | `I3` |
| `koka-lang/koka/lib/std/time/ut1.kk` への `mimoid-koka --dump-cst` | 終了コード 0 で構文解析が通る | `I4` |

## 受けいれ条件

- `A1`: `languages/koka/tests/adr0077.rs` の各テスト（`I1` から `I3`）がネイティブと Wasm の両方を含め通る。
- `A2`: `languages/koka` の `adr0060` と全テストおよび Clippy（`-D warnings`）が通る。
- `A3`: `koka-lang/koka` の全 81 ライブラリファイル（`lib/std/time/ut1.kk` を含む）すべてで `--dump-cst` が終了コード 0 で通ることを確かめる。

## テスト設計

`languages/koka/tests/adr0077.rs` に、境界の表の `I1` から `I3` に対するテストを先に書き、実装前に `I1` が失敗することを確かめてから `Koka.hpeg` を編集する。
`A3` は `koka-lang_koka.files` の全ファイルに対する `--dump-cst` 実行で確かめる。

## トレードオフ

外側の `{ ... }` の数を文法規則の引数として渡して引き回す案もあるが、`Statements` と `Expr` を経由するほぼすべての規則に引数を足す変更が必要になる。
`ImplEnd(m) / RBrace` の 1 行変更は、本家 `Syntax/Layout.hs`（254 行の暗黙閉じ優先と 262 行の明示 `}` ポップ）の優先順と完全に一致し、文法全体への影響を最小限に抑えられる。

## 参考文献

- [ADR 0060](0060-grammar-gaps-found-by-the-library-trial.md)
- koka-lang/koka `6ae3355` の `src/Syntax/Layout.hs`（254-266 行、285 行）と `lib/std/time/ut1.kk`（491-551 行、563-1117 行、1121-1160 行）
- 調べた版: tett23/mimoid `1c161dc` の `languages/koka/grammar/Koka.hpeg`（303-311 行、620-629 行）
