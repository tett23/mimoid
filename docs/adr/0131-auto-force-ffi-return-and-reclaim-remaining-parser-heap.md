# ADR 0131: 公開 FFI 戻り値の自動強制と正常パース後残存 28.5 MiB ヒープの回収

Status: accepted-pending

## 文脈

[ADR 0124](0124-haskell-inline-pragma-and-strict-let.md)〜[ADR 0130](0130-force-unboxed-tuple-sum-scrutinees.md) を統合した `main`（`fb04a00`）における `Emet` パーサー計測（[2026-12-18 計測報告](../research/2026-12-18-post-adr0130-speed-and-heap-measurement.md)）では、4 KB 入力の `peghs_parse_cbor_cst` 実行速度が 3.03 倍高速化され、1 回あたりのヒープ残留も 1.55 GB 級から約 54 分の 1 まで縮小した。
しかし、C 側ハーネスから `peghs_parse_cbor_cst` または `peghs_parse_cbor_bytes` を直接呼び出したとき、戻り値自体が `TAG_THUNK`（`0x54484e4b`）として返り、`__mimoid_drop` 後も 4 KB 正常パース時のみ 1 回あたり `29,862,544 B`（`28.5 MiB`）が `__mimoid_heap_in_use()` に残留する。

連続パース時のメモリ上限と FFI 境界の契約を完結させるため、公開 FFI エントリ戻り値の自動強制と、正常パース時にのみ残る `28.5 MiB` のヒープ残留の解消を定める。

## 調査した事項

[2026-12-18 計測報告](../research/2026-12-18-post-adr0130-speed-and-heap-measurement.md)（31〜42 行、65 行）において、同一バイナリ（`fb04a00`）で入力ごとの `__mimoid_drop` 後残留量を確認した。
20 KB 入力（`20,000 B`、構文エラー有り）の残留は `32,400 B`（`31.6 KiB`）、空入力（`0 B`）の残留は `14,912 B`（`14.6 KiB`）であるのに対し、4 KB 入力（`4,273 B`、構文エラー無し）では `29,862,544 B`（`28.5 MiB`）が残留する。

公開 FFI 戻り値が `TAG_THUNK` として返る直接の原因を、`languages/haskell/src/lower.rs` およびネイティブバックエンドで確認した。
`lower_program_with_exports`（`languages/haskell/src/lower.rs:181-217`）は末尾で `apply_exports(&mut core, prog, exports)?`（`languages/haskell/src/lower.rs:215`）を呼び出す。
`apply_exports`（`languages/haskell/src/lower.rs:394-448`）は、`exports.is_empty()` のとき早期リターンし（`languages/haskell/src/lower.rs:395-397`）、`exports` が非空のときも `orig_arity < type_arity`（ポイントフリー定義、`languages/haskell/src/lower.rs:413-435`）のラッパ生成経路でのみ `force_return(res, ret_ty)`（`languages/haskell/src/lower.rs:431`）を適用する。
`orig_arity >= type_arity` の `else` 枝（`languages/haskell/src/lower.rs:435-441`）は `param_types` のみを更新し、戻り値への `force_return` 適用を行わない。

さらに、`force_return`（`languages/haskell/src/lower.rs:253-272`）は外側の `force(res)` と 1 段目のタプル要素（型頭部が `(...)` で `args.len() >= 2` のとき）のみを強制する。
ネイティブバックエンドの `SsaTerm::Return { val }`（`crates/mimoid-native/src/aarch64.rs:6492-6500` および `crates/mimoid-native/src/x86_64.rs:6691-6699`）も、`func.is_pub` かどうかを問わず `val` を返却レジスタへ移してそのまま返却しており、`TAG_THUNK` の強制は行わない。

以下は未確定の推測であり、本 ADR の実装時に全ヒープ走査で確定させる対象である。
4 KB 正常パース時にのみ `29,862,544 B` が残留する現象は、正常パース時のみ構築される CST / CBOR 変換グラフ（`TAG_THUNK` 内の未強制サンク、クロージャ捕捉環境、または `TAG_BYTEARRAY` 等の構築中間物）が未強制のまま残るか、`__mimoid_drop` 時に一部オブジェクト種別（大アリティコンストラクタや循環・共有ノード）が回収されていない可能性が高い。

## 実装すること

1. **公開 FFI エントリ戻り値の自動強制（`languages/haskell/src/lower.rs` / ネイティブ出口）**:
   - `apply_exports`（`languages/haskell/src/lower.rs:394-448`）において、`orig_arity >= type_arity` の公開関数および `exports.is_empty()` 経路の公開関数に対しても、戻り値を WHNF（またはタプル構造の 1 段強制を含む `force_return` 相当）へ強制してから返す。
   - 公開 FFI 関数（`is_pub && name != "main"`）の戻り値が C 側へ `TAG_THUNK`（`0x54484e4b`）として露出しないことを保証する。
2. **4 KB 正常パース後残存 `28.5 MiB` のオブジェクト種別特定と解放修正**:
   - 既存の全ヒープ走査手法（[ADR 0129](0129-reclaim-runst-and-closure-heap-in-mcor.md) の調査で用いた到達可能・未到達オブジェクト種別ダンプ）を用い、4 KB 正常パース後・`__mimoid_drop` 後に `__mimoid_heap_in_use()` に残る `29,862,544 B` の内訳（タグ、関数シンボル、サイズ、RC 値）を特定する。
   - 特定した残留原因（戻り値強制後の二重保持、`__mimoid_drop` のタグ分岐漏れ、RC 推論漏れ、または非循環化漏れ）を修正し、`__mimoid_drop` 後の残留を `0 B` 級（定数メタデータを除く）へ削減する。

## 実装しないこと

- 公開 FFI 戻り値の任意深さ（無限リスト等を含む完全 NF）への強制。
- `crates/mimoid-native` のヒープタグ体系や参照カウント方式自体の変更。
- `peg-hs` 側の `Peg.Runtime.Cbor.Direct` 対応（別 ADR で扱う）。

## 不変条件

- I1: 任意の公開 FFI 関数（`orig_arity >= type_arity` の関数およびポイントフリー関数を含む）を C ABI 経由で呼び出したとき、戻り値のヘッダタグは `TAG_THUNK`（`0x54484e4b`）ではない。
- I2: 公開 FFI 関数がタプル型（`(a, b)` 等）を返すとき、外側のタプルおよび各要素のトップレベル値がいずれも `TAG_THUNK` ではない。
- I3: 4 KB 正常パース入力（`a275c32349f9fcf0.emet` 相当）、20 KB 構文エラー入力、および空入力（`0 B`）を `peghs_parse_cbor_cst` および `peghs_parse_cbor_bytes` で複数回連続実行し毎回戻り値を `__mimoid_drop` した後、`__mimoid_heap_in_use()` が実行前基準値から単調増加せず残留が定数上限（`64 KiB` 未満）に収まる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 遅延式を返す `orig_arity >= type_arity` の公開 FFI 関数を C から呼び出す | 戻り値のタグが `TAG_THUNK` ではなく評価済み値（スカラー、コンストラクタ、または `TAG_BYTEARRAY`）を返す | I1 |
| 遅延要素を含むタプルを返す公開 FFI 関数を C から呼び出す | タプル本体および各要素が `TAG_THUNK` ではない | I1, I2 |
| 空入力（`0 B`）、4 KB 正常入力、および 20 KB エラー入力を連続実行し毎回 `__mimoid_drop` する | いずれの入力でも 1 回あたりの残留が `64 KiB` 未満に収まり、反復で増加しない | I1, I3 |

## 受けいれ条件

- A1: `languages/haskell` および `crates/mimoid-native` の `adr0131` テスト群が `I1` から `I3` をすべて満たし、既存全言語テストに退行がない。
- A2: `Emet` 4 KB 正常入力（`a275c32349f9fcf0.emet`）の `peghs_parse_cbor_cst` / `peghs_parse_cbor_bytes` 連続実行において、`__mimoid_drop` 後の `__mimoid_heap_in_use()` 増加が `0 B`（初回定数初期化分を除く反復あたり増加 0）である。

## テスト設計

`languages/haskell/tests/` および `crates/mimoid-native/tests/` に以下の識別子名でテストを追加する。

- `adr0131_i1_public_ffi_forces_non_pointfree_return_thunk`: `orig_arity >= type_arity` の公開関数（遅延 `let` 式やサンク生成式をそのまま返す関数）を静的ライブラリとしてコンパイルし、C/Rust ハーネスから呼んだ戻り値のタグが `TAG_THUNK` でないことを検証する。
- `adr0131_i2_public_ffi_forces_tuple_return_elements`: タプルを返す公開関数をコンパイルし、返却されたタプルと各要素のタグが `TAG_THUNK` でないことを検証する。
- `adr0131_i3_repeated_parse_reclaims_heap_within_constant_bound`: 空入力・小規模正常パース・構文エラーあり入力を複数回連続実行して毎回 `__mimoid_drop` し、各回後の `__mimoid_heap_in_use()` が単調増加せず閾値未満に収まることを検証する。
- `adr0131_a2_emet_4kb_clean_parse_heap_retention_zero`: `Emet` 4 KB 正常入力（`a275c32349f9fcf0.emet`）に対して `peghs_parse_cbor_cst` と `peghs_parse_cbor_bytes` を複数回実行し、反復ごとの `__mimoid_heap_in_use()` 残留が解消されたことをベンチマークハーネスで確認する（結合検証）。

## トレードオフ

公開 FFI 戻り値の強制を `languages/haskell/src/lower.rs` の `apply_exports` で行う方式は、バックエンド（AArch64 / x86_64 / Wasm32）を横断して同一の強制規則を適用でき、さらに `force_return`（`languages/haskell/src/lower.rs:253-272`）が持つ型駆動のタプル要素強制をそのまま活用できる。
一方、ネイティブの `SsaTerm::Return` 側だけで強制する案は、タプル要素などの型情報を持たないため 1 段階目の `TAG_THUNK` しか外せず、戻り値型が `(ByteString, ...)` の場合に要素サンクが残る。
したがって、型情報を持つフロントエンドの `apply_exports` で公開関数の戻り値を強制し、バックエンドの設計を単純に保つ。

## 参考文献

- [Emet パーサー速度・ヒープ残留および全言語テスト計測（2026-12-18）](../research/2026-12-18-post-adr0130-speed-and-heap-measurement.md)
- [ADR 0129: MCOR の Perceus RC 漏れ、循環 MakeImmortal、および大アリティマスクによるヒープ残留の解消](0129-reclaim-runst-and-closure-heap-in-mcor.md)
- [ADR 0130: 非ボックス和および非ボックスタプルのパターン照合におけるスクルティニ強制と非リフトフィールドのサンク化抑止](0130-force-unboxed-tuple-sum-scrutinees.md)
- `languages/haskell/src/lower.rs:181-217, 253-272, 394-448`
- `crates/mimoid-native/src/aarch64.rs:6492-6500`
- `crates/mimoid-native/src/x86_64.rs:6691-6699`
