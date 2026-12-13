# ADR 0035: Emet AST を CBOR ストリームで受け取る

Status: accepted-pending

## 文脈

Emet AST を標準入力やファイルから CBOR で受け取り、入力全体のバイト列を保持せずに復号する。
一回のコンパイルは、従来の AST JSON と同じ `decls` を持つ一つの Emet モジュールを受け取る。
ここでストリームとは、その一つのデータ項目を EOF まで順に読み出す入力を指す。

## 調査した事項

[ADR 0016](0016-binary-mcore-ir-and-crate-api.md) の CLI は標準入力に `read_to_end` を使い、AST を JSON テキストとして復号する。
[Emet AST デコーダ](../../src/emet/ast.rs#L263) は JSON パーサが生成した `JsonValue` の `decls` を読み、既存の宣言デコーダに渡す。
[Emet 文法](../../grammar/Emet.hpeg#L245) は数値リテラルの字面を文字列で出力する。

peg-hs の `--format cbor` は、`cst`、`ast`、`errors` をまとめた解析結果を出力する。
この解析結果の外側のマップと、mimoid の Emet AST のルートマップは形が異なる。

## 実装すること

`compile` と `lower-emet` に明示的な `--input-format ast-cbor` を追加する。
入力が `-` なら標準入力から、それ以外ならファイルから同じ逐次デコーダで読む。
`compile` の CBOR 入力は、既存の AST JSON と同じコンパイラへ渡す。
`lower-emet` は既存の MCOR 出力を返す。

CBOR のトップレベルは `decls` に配列を持つ Emet AST のマップとする。
復号後は既存の宣言デコーダを再利用し、JSON 文字列に再エンコードする工程を挟まない。
`--source` と `--parser` の両方がある場合は、CBOR で受け取ったルートモジュールを既存のインポート解決に渡す。
インポート用パーサが返すデータは従来どおり JSON とする。

## 実装しないこと

一つの入力で複数のデータ項目を連結する CBOR Sequence、peg-hs の解析結果全体の取り込み、CBOR 出力を扱わない。
MCOR のスキーマと既存入力形式の自動判定は変更の対象外とする。

## 型とデータ構造

```rust
pub fn parse_module_cbor(input: impl std::io::BufRead) -> Result<Module, AstError>;

pub fn compile_ast_cbor(
    input: impl std::io::BufRead,
    opts: &CompileOptions,
) -> Result<CompileOutput, CompileError>;
```

両 API は `emet-frontend` フィーチャに属する。
CBOR の整数は十進の `JsonValue::Num` に変換する。
テキスト、配列、文字列キーのマップ、真偽値、null は対応する `JsonValue` に変換する。
AST の浮動小数点リテラルは、既存の文法と同じ文字列で表す。
マップキーの重複や、AST に対応しない CBOR の値の種類はデコードエラーとする。

## アルゴリズム

デコーダは `BufRead` の読み出し位置を進め、各値を読み取った順に復号する。
確定長と不定長の配列、マップ、テキスト文字列を扱う。
不定長のテキストは、RFC 8949 に従い各 CBOR チャンクを個別に UTF-8 として検証する。
OS が返す読み出しの境界は CBOR チャンクの境界と独立しているため、読み出しをまたぐ整数や文字も復号する。

入れ子の上限には既存の `JSON_MAX_DEPTH` を使う。
宣言された長さだけを根拠に一括確保せず、実際に読んだ要素やバイトに応じて確保する。
完全なモジュールを復号した後に EOF を確認し、途中の EOF や末尾の余分なデータをデコードエラーにする。
出力先への書き込みはデコードとコンパイルの成功後に行う。

## CLI の呼び出しとヘルプ

```text
mimoid compile <input|-> -o <out> [--input-format <auto|ast|ast-cbor|mcore-ir>]
mimoid lower-emet <input|-> -o <out.mcore|-> [--input-format <ast|ast-cbor>]
```

ヘルプの入力形式欄に上の選択肢を追加する。
`lower-emet` の既定値は `ast` とする。
次の例では標準入力とファイルから、それぞれ同じ CBOR AST を処理する。

```sh
mimoid compile - --input-format ast-cbor -o module.wasm < module.ast.cbor
mimoid lower-emet module.ast.cbor --input-format ast-cbor -o module.mcore
```

デコードエラーは標準エラーにバイトオフセットを示して終了コード 1 を返す。
フィーチャ無効時や、MCOR 入力専用の `--link-mcor` と併用した場合は終了コード 2 とする。

## 不変条件

- I1: 同じ Emet AST を表す受理可能な JSON と CBOR は、同じオプションでバイト列が等しいコンパイル成果物または MCOR を生成する。
- I2: 正常な入力の復号結果は、`BufRead` が返すバイトの区切り方に依存しない。
- I3: 不完全な項目、余分なデータ、重複キー、不正 UTF-8、上限を超す入れ子はデコードエラーとなり、CLI の出力先を変更しない。
- I4: 従来の JSON と MCOR の呼び出しは同じ結果を返し、`emet-frontend` 無効のビルドは CBOR 指定を終了コード 2 で拒否する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 一つの AST を 1 バイトずつ返す入力 | 連続した入力と同じ結果 | I1, I2 |
| 確定長と不定長で書いた同じ `decls` | 同じ成果物 | I1, I2 |
| 空、途中の EOF、完全な項目の後ろに 1 バイト | デコードエラー | I3 |
| `JSON_MAX_DEPTH` の境界と上限超過 | 既存 JSON と同じ深さ制約 | I3 |
| `--no-default-features` で `ast-cbor` | 終了コード 2 | I4 |

## 受けいれ条件

- A1: ファイルと標準入力の両経路で、`compile` と `lower-emet` が対応する JSON 入力と同じ出力を返す。
- A2: ネイティブ版と `wasm32-wasip1` 版で同じ CBOR 入力のコンパイル成果物が一致する。

## テスト設計

実装前に、境界表と受けいれ条件に対応するテストを追加し、現行実装で失敗することを確認する。
`adr0035_i1_i2_cbor_fragments_match_json` は確定長、不定長、1 バイト読み出しを確認する。
`adr0035_i3_invalid_stream_preserves_output` は不正入力と既存出力ファイルの保持を確認する。
`adr0035_i4_existing_input_formats_remain_available` は JSON、MCOR、フィーチャ無効時の CLI を確認する。
`adr0035_a1_cli_cbor_stdin_and_file_match_json` と `adr0035_a2_wasip1_and_native_match` は二つの入口とホストで出力を比較する。

## トレードオフ

逐次復号によりエンコード済み入力全体のコピーを省ける。
コンパイラは AST をメモリに持ち、EOF を確認してから処理を進める。
一回の呼び出しの入力を一つのモジュールに定めることで、既存のコンパイルと出力の境界を保つ。

## 参考文献

- [RFC 8949 §3.2](https://www.rfc-editor.org/rfc/rfc8949.html#section-3.2)
- [RFC 8742 §2](https://www.rfc-editor.org/rfc/rfc8742.html#section-2)
- [peg-hs ADR 0107](https://github.com/tett23/peg-hs/blob/065acb7/docs/adr/0107-cbor-output-of-the-parse-command.md)
- [peg-hs の解析結果の定義](https://github.com/tett23/peg-hs/blob/065acb7/packages/peg-runtime/src/Peg/Runtime/Json.hs#L98-L104)
