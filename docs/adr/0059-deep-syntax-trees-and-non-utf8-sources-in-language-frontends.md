# ADR 0059: 言語のフロントエンドで、深い構文木と UTF-8 でないソースを受け付ける

Status: accepted-pending

## 文脈

言語のフロントエンドは、libpeghs が返す構文木の JSON を、`mimoid` の `parse_json`（`src/json.rs`）で読む（`languages/common/src/peghs.rs` の `parse_cst`）。
`parse_json` は、[ADR 0026](0026-independent-coverage-fuzzing-and-input-hardening.md) で、外から来る JSON の入れ子を 512 段までに制限した。
しかし、構文木の JSON の入れ子は、ソースの式の入れ子に比例する。
長い `;` の並びや `match` の腕は右に入れ子になるので、実際のライブラリのファイルで 512 段を超える。

また、CLI はソースを `fs::read_to_string` で読み（`languages/common/src/cli.rs` 337 行、352 行）、UTF-8 でないファイルを読めない。
libpeghs も、UTF-8 でない入力を拒む（`peghs.rs` の `parse_cst`、`rc == 2`）。
しかし、選んだライブラリには、Latin-1 や Windows-1252 で書かれたファイルがある。

この ADR は、構文木の JSON を入れ子の段数に依らずに読み、UTF-8 でないソースを Latin-1 として読み替える。

## 調査した事項

2026-12-15 に、[ADR 0056](0056-nested-modules-and-namespaces-in-language-frontends.md) を入れたコンパイラで、選んだライブラリを同じ言語の依存と一緒にコンパイルした。
OCaml の 10 個のライブラリは全て、F# の 1 個のライブラリは、構文木の読み込みかファイルの読み込みで止まった。

| 止まった理由 | ライブラリ | 最初に止まったファイル |
| --- | --- | --- |
| `CST JSON decode error: JSON nesting depth exceeds maximum 512` | dream、lwt、base、irmin、cohttp、owl | lwt の `src/core/lwt.ml`、base の `src/string0.ml` など |
| `stream did not contain valid UTF-8` | core、bonsai、hardcaml、incremental | Jane Street core の `core/src/bigbuffer.ml` |
| `stream did not contain valid UTF-8` | F# の Deedle | `src/Deedle/Vectors/VirtualVector.fs` |

検査に使う 9,234 個のソースファイルのうち、UTF-8 として読めないもの（Perl の `utf8::decode` が失敗するもの）は 3 個だった。
3 個とも中身を確かめた。
そのうち 2 個は、Jane Street core の同じファイルの、別の取得元の版である。

- `core/src/bigbuffer.ml` の 202 行と 203 行は、引用符で囲んだ生のバイト 0xE9 と 0xE0 の文字のリテラルである（Latin-1 の `é` と `à`）。OCaml の文字のリテラルは 1 バイトを表す（ocaml/ocaml の `parsing/lexer.mll` 606-607 行）。
- `VirtualVector.fs` の 574 行は、コメントの中の 0x97 である（Windows-1252 のダッシュ）。

## 実装すること

### 構文木の JSON を段数に依らず読む

`languages/common` に、構文木の JSON を読む専用の読み手を置く。
この読み手は、再帰の代わりに明示のスタックを使い、入れ子の段数に上限を設けない。
libpeghs が返す構文木の形だけを読み、ほかの形の JSON はエラーにする。
読む形は、今の `parse_cst` と同じく、最上位の `cst` と `errors`、節の `type`、`kind`、`label`、`range`（`start` と `end` の `offset`、`line`、`column`）、`text`、`children` である（`languages/common/src/peghs.rs` 192-266 行）。
`trivia_kinds` の節を除く処理も、今と同じに行う。
外から来る JSON は、今までどおり [ADR 0026](0026-independent-coverage-fuzzing-and-input-hardening.md) の `parse_json` で読む。

構文木を下ろす関数は、構文木の深さに比例して再帰する。
深い構文木でスタックがあふれないように、`languages/common` の `compile_program` は、構文解析から下ろしまでを、スタックを 512 MiB にしたスレッドで動かす。
CLI もテストも `compile_program` を通すので、同じスタックで動く。
構文木の節を捨てる処理（`Drop`）も、再帰せずに明示のスタックで行う。

### UTF-8 でないソースを Latin-1 として読む

CLI は、ソースをバイト列で読む。
UTF-8 として正しいときは、今までどおり UTF-8 として扱う。
正しくないときは、ファイル全体を Latin-1 として読み、各バイトを同じ番号の Unicode の文字に置き換えた UTF-8 の文字列にしてから、構文解析に渡す。
このとき、`<ファイル>: warning: decoded as Latin-1` を、ファイルごとに一回の実行で一度だけ標準エラーに出す。
同じファイルを二度読むとき（`--dump-cst` と `-o` を同時に渡したときなど）も、一度だけ出す。
構文木の行と列は、読み替えた後の文字で数える。
Latin-1 の一つのバイトは一つの文字になるので、行と列は元のファイルのバイトの位置と同じになる。

OCaml のフロントエンドは、Latin-1 として読んだファイルの文字と文字列のリテラルを、下ろすときに、各文字を元のバイトに戻す。
OCaml のほかの言語は、リテラルを読み替えた後の文字のまま扱う。
引用符で囲んだ生のバイト 0xE9 は、1 バイトの 0xE9 になる。
UTF-8 として読んだファイルのリテラルは、今までどおり UTF-8 のバイト列にする。

## 実装しないこと

- Latin-1 のほかの符号化（Shift_JIS、UTF-16 など）の検出。UTF-16 は BOM があっても扱わない。
- Windows-1252 の 0x80 から 0x9F の文字への読み替え。Latin-1 の制御文字として読む。調べた 3 個のファイルでは、コメントの中にしか現れなかった。
- [ADR 0026](0026-independent-coverage-fuzzing-and-input-hardening.md) の外から来る JSON の上限の変更。

## 型とデータ構造

ソースの符号化を下ろしまで伝えるため、`languages/common` の CLI が各フロントエンドに渡す入力に、符号化の印を足す。

```rust
pub enum SourceEncoding { Utf8, Latin1 }

pub struct SourceText {
    pub path: PathBuf,
    pub text: String,              // 構文解析に渡す UTF-8 の文字列
    pub encoding: SourceEncoding,  // 元のファイルの読み方
}
```

`compile_program` と、[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の `ModuleFrontend` の `parse`、`collect_interface`、`compile_source` は、`(パス, 文字列)` の組の代わりに `SourceText` を受け取る。

## 不変条件

- `I1`: 構文木の JSON の入れ子の段数が 512 を超えても、構文木を読める。
- `I2`: 構文木の読み手と節を捨てる処理は、境界の表の段数で、スタックをあふれさせずに終わる。
- `I3`: 入れ子の深い式（10,000 段の `;` の並び）を持つソースを、下ろしてコンパイルできる。
- `I4`: UTF-8 として正しいソースの扱いは変わらない。
- `I5`: UTF-8 として正しくないソースは、Latin-1 として読み、ファイルごとに警告を一度出してコンパイルを続ける。
- `I6`: OCaml で、Latin-1 として読んだファイルの文字と文字列のリテラルは、元のバイトになる。
- `I7`: [ADR 0026](0026-independent-coverage-fuzzing-and-input-hardening.md) の `parse_json` は、513 段の入れ子を今までどおり拒む（この ADR はその上限を変えない）。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 構文木の JSON の入れ子が 600 段になる OCaml のソース | コンパイルできる | `I1` |
| 10,000 段の `;` の並び | コンパイルでき、出力が正しい | `I2`、`I3` |
| `print_string "é"` を UTF-8 で書いたソース | 0xC3 0xA9 の 2 バイトを出力する（今までと同じ） | `I4` |
| `print_char` に、引用符で囲んだ生のバイト 0xE9 の文字のリテラルを渡す OCaml のソース | 警告を出し、0xE9 の 1 バイトを出力する | `I5`、`I6` |
| コメントに 0x97 を持つ F# のソース | 警告を出し、コンパイルできる | `I5` |
| `parse_json` に 513 段の配列 | `Err` | `I7` |

## 受けいれ条件

- `A1`: 境界の表の各行のテストが通る。
- `A2`: 既存のテストが、テストのプログラムを変えずに全て通る。
- `A3`: 選んだライブラリの検査を回し直し、構文木の段数とファイルの符号化で止まるライブラリが無くなったことを、`docs/research/` の新しい文書に記録する。

## テスト設計

`languages/common/tests/` に構文木の読み手と符号化のテストを、`languages/ocaml/tests/` と `languages/fsharp/tests/` に境界の表のソースのテストを、先に書いて失敗することを確かめてから実装する。
テストの名前は `adr0059_i1_cst_deeper_than_512_levels_is_read` のように、ADR の番号と不変条件の番号で始める。
出力を確かめる行は、ネイティブと Wasm の両方で動かす。
`A3` は手で動かして確かめる。

## トレードオフ

構文木の専用の読み手を足すと、JSON の読み手が二つになる。
`parse_json` の上限を上げる選択は、[ADR 0026](0026-independent-coverage-fuzzing-and-input-hardening.md) が外から来る入力に対して決めた安全の上限を緩め、再帰によるスタックのあふれの危険を戻す。
libpeghs の出力は mimoid の中で作られた構文木なので、外から来る JSON とは別の読み手で扱う。

UTF-8 でないファイルを Latin-1 として読む選択は、どのバイト列も文字列に読み替えられ、元のバイトに戻せる。
OCaml は、ソースをバイトの並びとして扱い、文字のリテラルを 1 バイトとする。
Latin-1 として読むと、この扱いと一致する。
代わりに、UTF-8 として正しくない Shift_JIS などのファイルも、誤った文字のまま読んでしまう。
警告を出すので、利用者は気付ける。

## 参考文献

- [ADR 0026](0026-independent-coverage-fuzzing-and-input-hardening.md)
- [ADR 0056](0056-nested-modules-and-namespaces-in-language-frontends.md)
- 調べた版: tett23/mimoid `3bd3627` の `src/json.rs`、`languages/common/src/peghs.rs`、`languages/common/src/cli.rs`
- janestreet/core の `core/src/bigbuffer.ml`、fslaborg/Deedle の `src/Deedle/Vectors/VirtualVector.fs`（検査に使った版）
