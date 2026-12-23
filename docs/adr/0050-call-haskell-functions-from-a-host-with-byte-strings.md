# ADR 0050: ホストから、バイト列を受け取りバイト列を返す Haskell の関数を呼ぶ

Status: superseded [{"part":"「Haskell の `ByteString`」のうち、中の表現をそのまま渡すこと","by":["docs/adr/0198-complete-haskell-text-and-bytestring.md"],"kind":"replace"},{"part":"不変条件 I2 のうち、後の ADR の 2 節の一覧に無い場所の `ByteString`","by":["docs/adr/0198-complete-haskell-text-and-bytestring.md"],"kind":"replace"},{"part":"不変条件 I4 のうち、Haskell の関数が返す構築子のフィールドを、`AbiManifest` にバイト列の型として書くこと","by":["docs/adr/0198-complete-haskell-text-and-bytestring.md"],"kind":"replace"}]

## 文脈

Emet は、peg-hs が生成したパーサーを mimoid でネイティブの静的なライブラリにし、Rust の側から呼ぶ（[Emet ADR 0071](https://github.com/tett23/emet/blob/main/docs/adr/0071-embed-the-parser-compiled-by-mimoid.md)）。
呼ぶ関数は [peg-hs ADR 0136](https://github.com/tett23/peg-hs/blob/main/docs/adr/0136-compile-generated-parsers-with-mimoid.md) の `peghs_parse_cbor_cst` で、UTF-8 のソースのバイト列を受け取り、戻り値の符号と CBOR のバイト列を返す。
CBOR は UTF-8 の文字列として正しいとは限らないので、文字列ではなくバイト列で受け渡す必要がある。

mimoid は、組み込みの出力でホストと値を受け渡す決まりを [ADR 0018](0018-host-effects-metering-and-embed-abi.md) で決めている。
その決まりが往復を保証する値は、文字列、代数的データ型、リスト、`HostOpaque` で、バイト列は含まれていない。
この ADR は、組み込みの出力の値の受け渡しにバイト列を足し、Haskell の `ByteString` の値をそのまま公開の関数の引数と戻り値に使えるようにする。

## 調査した事項

調べたのは mimoid `b620a21008682af91256ec03840c0c4cfae5c5f0` である。

- 中間表現の組み込みの演算に、バイト列の `BytesNew`、`BytesLen`、`BytesGet`、`BytesSet` がある（`src/mcore.rs` の `PrimOp`）。
  Wasm の出力では、バイト列はタグ `TAG_BYTEARRAY`（`"BARR"`）のヒープのオブジェクトである（`src/wasm.rs` の 34 行）。
- [ADR 0018](0018-host-effects-metering-and-embed-abi.md) の不変条件 `I5` は、ライブラリの出力で、文字列、代数的データ型、リスト、`HostOpaque` を `__mimoid_alloc` で作って渡し、受け取った値を `__mimoid_drop` で解放できることを求める。
  バイト列はこの一覧に無い。
- 同じ ADR で、出力は `AbiManifest` を返す。
  公開の関数の引数と戻り値の型は `AbiFuncSig`、構築子のフィールドの型は `AbiCtorSig` の `field_types` で、どちらも `ValType` で書く（`src/lib.rs` の 248 行から 263 行）。
  `ValType` は `Scalar`、`HeapPtr`、`SmallInt`、`HostOpaque`、`Float64`、`Unknown` の 6 つで、バイト列の型は無い（`src/builtins.rs` の 4 行から 11 行）。
- 同じ ADR のライブラリの出力の書き出し（`__mimoid_alloc`、`__mimoid_drop`、`__mimoid_remaining_fuel`、`__mimoid_last_error`、`__mimoid_reset_heap` など）に、ヒープの使用量を返すものは無い（[ADR 0018](0018-host-effects-metering-and-embed-abi.md) の「ホスト向けメモリ管理エクスポートと所有権規則」）。
- Haskell のフロントエンドは、書き出しの一覧にある最上位の関数を、修飾しない名前の公開の関数として出す（`languages/haskell/src/lower.rs` の `fn_sym` と `is_exported`、225 行から 241 行）。
  書き出しの一覧が無いときは、`main` のほかの全ての最上位の関数を公開する。

ネイティブの静的なライブラリで、Rust の側から公開の関数を呼び、文字列を受け渡す手順は、この調査では試していない。

## 実装すること

### バイト列の受け渡し

組み込みの出力の値の受け渡しに、バイト列を足す。

- ホストは、`__mimoid_alloc` で長さを指定してバイト列の値を作り、中身を書いて公開の関数に渡せる。
- 公開の関数が返したバイト列の値から、ホストは長さと中身の先頭の位置を読める。
  読んだ後は `__mimoid_drop` で解放する。
- `ValType` にバイト列の型を足す。
  公開の関数の引数と戻り値（`AbiFuncSig`）と構築子のフィールド（`AbiCtorSig` の `field_types`）がバイト列のとき、その型として書く。
- ヒープの使用中のバイト数を返す書き出し `__mimoid_heap_in_use` を、ライブラリの出力に足す。
- 配置（ヘッダ、長さの位置、中身の位置と整列）は、Wasm とネイティブで同じにし、仕様書に書く。

### Haskell の `ByteString`

`ByteString` の表現は [ADR 0049](0049-haskell-base-library-for-peg-runtime.md) が決め、ずらした位置を持たないバイト列の値そのものである。
この ADR は、その値をそのまま公開の関数の境界で受け渡す。
公開の関数の引数と戻り値の `ByteString` は、`AbiManifest` でバイト列の型として書く。
タプル `(Int, ByteString)` を返す関数は、今の代数的データ型の受け渡しのとおりに、二つの要素を持つ値として返す。
そのタプルの構築子の `field_types` は、二つ目をバイト列の型として書く。

### Rust から呼ぶ例

`examples/` に、Haskell の関数 `echoBytes :: ByteString -> (Int, ByteString)`（`echoBytes b = (BS.length b, b)`） を `aarch64-apple-darwin` と `x86_64-unknown-linux-gnu` の静的なライブラリにし、Rust から呼ぶ例を置く。
この例は、Emet が `peghs_parse_cbor_cst` を呼ぶ形と同じ形にする。

## 実装しないこと

- ホストの側の言語ごとの束縛（Rust のクレートなど）は作らない。
  例だけを置く。
- バイト列の中身を写さずに共有する仕組み（ホストのメモリをそのまま渡すこと）は作らない。
- `wasm32-wasip2` のコンポーネントの型への対応は、[ADR 0018](0018-host-effects-metering-and-embed-abi.md) と同じく扱わない。

## 不変条件

- `I1`: ホストが作って渡したバイト列は、公開の関数の中で、同じ長さと同じ中身の `ByteString` として読める。
- `I2`: 公開の関数が返した `ByteString` を、ホストは同じ長さと同じ中身で読める。
  中身に 0 のバイトや UTF-8 として正しくない並びがあっても変わらない。
- `I3`: 同じ関数を 10,000 回呼び、毎回返った値を `__mimoid_drop` で解放したとき、最後の呼び出しの後の `__mimoid_heap_in_use` は、最初の呼び出しの後の値より 4 KiB 以上大きくならない。
- `I4`: 公開の関数の引数か戻り値、またはそれが返す構築子のフィールドが `ByteString` のとき、`AbiManifest` はその位置をバイト列の型として書く。
- `I5`: バイト列の値の配置（ヘッダ、長さの位置、中身の位置と整列）は、Wasm とネイティブ 4 種で同じである。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 長さ 0 のバイト列 | 長さ 0 のバイト列と `0` が返る | I1, I2 |
| `0x00`、`0xFF`、`0xC3 0x28`（UTF-8 として正しくない） | 同じバイト列と、その長さ（`1`、`1`、`2`）が返る | I1, I2 |
| 1 MiB のバイト列 | 同じバイト列と長さ `1048576` が返る | I1, I2 |
| 同じ関数を 10,000 回呼び、毎回解放する | `__mimoid_heap_in_use` の増加が 4 KiB 未満 | I3 |
| 同じ `echoBytes` を Wasm と `aarch64-apple-darwin` でコンパイルし、返ったバイト列の値のヘッダと中身の位置を読む | 同じ位置と同じ整列 | I5 |
| `echoBytes` の `AbiManifest` | 引数がバイト列、戻り値が 2 要素の構築子で、その二つ目のフィールドがバイト列 | I4 |

## 受けいれ条件

- `A1`: `examples/` の例が、`aarch64-apple-darwin` と `x86_64-unknown-linux-gnu` で、Rust から呼べて、境界の表の `I1` と `I2` の行の値を返す。
- `A2`: Wasm（`wasm32-unknown-unknown`）のライブラリの出力でも、境界の表の各行を満たす。

## テスト設計

先に境界の表の各行を、ネイティブの静的なライブラリと Wasm のライブラリの両方の結合テスト（`adr0050_i1_...` のように不変条件の番号を名前に入れる）として書き、未実装のときに失敗することを確かめる。
`adr0050_i3_...` は、`__mimoid_heap_in_use` を最初の呼び出しの後と 10,000 回目の後に読んで比べる。
A1 は、例を CI の対象のターゲットでビルドして動かす。

## トレードオフ

バイト列を文字列の値で代用する道もある。
文字列の値は長さとバイト列を持つので、中身が UTF-8 でなくても運べる可能性がある。
しかし、文字列の値に UTF-8 でない中身を入れると、文字列の演算（`StrLen` など）の前提を壊すおそれがあり、型の上で区別できない。
バイト列を独立した型として受け渡すほうが、`AbiManifest` で区別でき、ホストの側の誤りも見つけやすい。

## 参考文献

- [ADR 0018](0018-host-effects-metering-and-embed-abi.md)
- [ADR 0049](0049-haskell-base-library-for-peg-runtime.md)
- [Emet ADR 0071](https://github.com/tett23/emet/blob/main/docs/adr/0071-embed-the-parser-compiled-by-mimoid.md)
- [peg-hs ADR 0136](https://github.com/tett23/peg-hs/blob/main/docs/adr/0136-compile-generated-parsers-with-mimoid.md)
- mimoid `b620a21`、`src/mcore.rs`（`PrimOp`）、`src/wasm.rs`（34 行）、`languages/haskell/src/lower.rs`（225 行から 241 行）
