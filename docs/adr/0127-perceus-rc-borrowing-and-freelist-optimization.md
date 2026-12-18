# ADR 0127: Perceus RC 借用推論の拡張とフリーリスト初期化の最小化

Status: accepted-pending

## 文脈

`Emet` パーサーの 4 KB 入力（3 回連続実行）におけるプロファイルでは、`__mimoid_drop`（19.8%）、`__mimoid_alloc`（18.5%）、`__mimoid_free_cell`（7.9%）、`__mimoid_dup`（7.9%）の 4 関数だけでワーカー CPU サンプルの 54.1% を占めている。また、`/usr/bin/time -l` による計測では、1 回実行時の最大 RSS が 1.48 GiB（1,583,906,816 B）、2 回連続実行時が 2.92 GiB（3,138,306,048 B）に達し、1 回あたり約 1.55 GB のセルが解放されずに残留する現象（[ADR 0123](0123-reclaim-runst-and-closure-heap-in-mcor.md) でも別途報告）が確認されている。

[ADR 0124](0124-haskell-inline-pragma-and-strict-let.md) と [ADR 0125](0125-unboxed-tuples-sums-and-state-token-elimination.md) により不要なサンクとボックス化タプルを減らした後も、残存する関数呼び出し、クロージャ構築、およびフリーリスト経由のセル再利用において、過剰な RC 操作とゼロクリア処理が性能を圧迫する。

本 ADR は、MSSA の Perceus 借用推論（`borrowed_params`）の拡張、フリーリスト再利用時のゼロクリア最小化、および実行終了後の未解放セル残留原因の解消を定める。

## 調査した事項

`crates/mimoid-ir/src/mssa.rs:51-64` の `SsaFunc` は `borrowed_params: BTreeSet<usize>` を持つが、`mssa.rs:788-793` の推論は `!is_vreg_reused(&builder.blocks, r)` のみに基づいている。`is_vreg_reused`（`mssa.rs:823-840`）は、パラメータ `r` が `DropReuse` や `AllocReuse` に使われていないかだけを調べる単一関数内の判定であり、呼び出し先やクロージャ捕捉における実質的な非所有（読み取り専用）利用を十分に活用できていない。

ネイティブバックエンドの `crates/mimoid-native/src/aarch64.rs:1950-1970` では、クロージャの部分適用・捕捉コピーのたびに要素ごとへ `__mimoid_dup` を発行している。また、`__mimoid_force`（`aarch64.rs:1975-2011`）も、評価済みサンクから `cached_val` を取り出す際に `ptr_mask` が非ゼロであれば毎回 `__mimoid_dup` を呼ぶ。

フリーリスト機構については、`crates/mimoid-native/src/aarch64.rs:1020-1037` の `__mimoid_alloc` がフリーリストビン（`DATA_OFF_FREELIST_BINS`）からブロックを取り出す際、ブロック全体（最大 256 バイト）を 8 バイトずつゼロクリアする `zero_loop` を毎回実行している。さらに、`aarch64.rs:1618-1693` の `__mimoid_free_cell` は解放セルをフリーリストビンへ戻すか `_munmap`（または `__NR_munmap`）で返却する実装を持つにもかかわらず、4 KB 入力の 2 回連続実行で page reclaims が 96,399 から 192,582 へほぼ倍増しており、`parse` 段で確保されたセルの一部が `__mimoid_drop` に到達せず残留していることが確認された。

## 実装すること

1. **Perceus `borrowed_params` 推論の拡張と `dup`/`drop` 削減**:
   - `crates/mimoid-ir/src/mssa.rs` において、読み取り専用でエスケープしない引数（コンストラクタ格納・クロージャ捕捉・戻り値返却に回らず、参照やプリミティブ読み取り・フィールド取り出しのみに使われる引数）を積極的に `borrowed_params` として認定する。
   - 借用パラメータの呼び出し境界では、呼び出し元の `dup` と呼び出し先の `drop` の対を省略する。
   - 単一所有者（RC = 1）が静的に分かるサンク強制や直後の消費経路では、`__mimoid_dup` と直後の `__mimoid_drop` の相殺を強化する。
2. **フリーリスト取得時のゼロクリア最小化**:
   - `crates/mimoid-native/src/aarch64.rs`（および `x86_64.rs` の同等経路）において、フリーリストからポップしたブロックの全ペイロードを `zero_loop` で初期化する代わりに、呼び出し元が全フィールドを即座に上書きする固定サイズコンストラクタ／クロージャ確保では、ヘッダ（RC・タグ等）のみの初期化へ削減する。
   - ポインタスキャンが必要な可変長オブジェクトや部分初期化経路では、必要なヘッダおよび未初期化スロットのみをゼロ初期化する。
3. **未解放セル残留原因の特定と回収**:
   - `Emet` パーサー実行時に 1 回あたり約 1.48 GiB 残留するセルの内訳（未評価サンクの循環参照、`ST` 領域内の `MutArray` / `STRef`、クロージャ捕捉環境など）をヒープタグ別集計で特定し、[ADR 0123](0123-reclaim-runst-and-closure-heap-in-mcor.md) の不変条件と整合する形で `__mimoid_drop` による回収または再利用を完了させる。

## 実装しないこと

- 参照カウント方式からトレース型 GC（Boehm GC 等）への全面移行。
- マルチスレッド共有オブジェクトの非アトミック RC 操作への緩和（`is_mt` 時の `ldaxrw` / `stlxrw` の安全性は維持する）。

## 型とデータ構造

`crates/mimoid-ir/src/mssa.rs` の借用解析では、各パラメータ `VReg` が関数内でエスケープするかどうかを判定するエスケープ集合 `escaping_vregs` を導入する。

- エスケープ条件: `Ret` による返却、`MakeCon` / `Closure` / `MakeThunk` への格納、`ArraySet` / `RefSet` への格納、および非借用パラメータ位置での関数呼び出し。
- 上記のいずれにも該当せず、かつ `DropReuse` 対象でないパラメータを `borrowed_params` に登録する。

## 不変条件

- I1: 借用パラメータとして認定された引数を持つ関数をループ内で反復呼び出ししても、その引数に対する `__mimoid_dup` / `__mimoid_drop` が増加せず、プログラム終了後のヒープ使用量が実行前と一致する（リークしない）。
- I2: フリーリストから再割り当てされたブロックの全フィールドが、次の読み取りや `drop` のスキャン時点で未初期化の旧データ（ダングリングポインタ）を含まない。
- I3: `Emet` パーサー（4 KB 入力）で `peghs_parse_cbor_cst` を実行し、戻り値を `__mimoid_drop` で解放した後、確保されたセルがリークせず残留メモリが定数上限内に収まる。
- I4: マルチスレッド環境（`is_mt == true`）で同一クロージャを複数スレッドから参照した場合でも、RC の競合による二重解放や早期解放が発生しない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 読み取り専用引数 `x` を 10,000 回参照する関数 | 引数 `x` の RC が増減せず正常に値を返す | I1 |
| 解放直後のセルと同サイズの新規コンストラクタ確保 | フリーリストから再利用され全フィールドが正しく書き込まれる | I2 |
| `Emet` 4 KB 入力の連続 10 回実行と都度 `drop` | 1 回目と 10 回目で最大 RSS が線形増加しない | I3 |
| 2 スレッド共有クロージャの並列実行と解放 | 二重解放やクラッシュを起こさず終了する | I4 |

## 受けいれ条件

- A1: `mimoid` の全既存テスト（マルチスレッド安全性テストを含む）がパスする。
- A2: `Emet` パーサー 4 KB 入力において、`__mimoid_dup` と `__mimoid_drop` の合計実行時間が削減され、連続実行時のメモリ消費が線形増加しなくなる。
- A3: `I1` から `I4` を検証する単体テストおよび回帰テストが追加され、すべてパスする。

## テスト設計

`crates/mimoid-ir/tests/` および `crates/mimoid-native/tests/` に以下のテストを追加する。

- `adr0127_i1_borrowed_params_elides_rc`: 読み取り専用の配列・コンストラクタ引数を持つ関数で、`borrowed_params` に登録され `SsaInst::Dup` / `SsaInst::Drop` が生成されないことを検証する。
- `adr0127_i2_freelist_minimal_zero_no_stale_ptr`: 大きいペイロード（ポインタ値を含む）を解放した後、同ビンから再利用したコンストラクタを `drop` しても旧ポインタを誤って `drop` しないことを検証する。
- `adr0127_i3_repeated_parse_bounded_rss`: `peghs_parse_cbor_cst` 相当の `runST` + 再帰クロージャ処理を 10 回連続実行し、各回 `drop` 後の `__mimoid_heap_in_use()` が単調増加しないことを検証する。
- `adr0127_i4_mt_closure_rc_safety`: マルチスレッドで共有クロージャを同時適用・解放し、データ競合や二重解放が起きないことを検証する。

## トレードオフ

フリーリスト取得時のゼロクリア省略は、確保後に全フィールドを書き込む保証がある経路に限定しないと、旧ポインタの残存による二重解放（`__mimoid_drop` の再帰解放時の誤参照）を招く危険がある。そのため、ゼロクリア省略は全フィールド初期化が SSA 上で保証される固定長コンストラクタ・クロージャに限定し、可変長・部分初期化経路では従来どおりゼロクリアを残すことで安全性を担保する。

また、借用推論の適用範囲を広げると呼び出し規約（所有・借用の区別）が呼び出し元と呼び出し先で一致する必要があるため、関数型情報（`SsaFunc::borrowed_params`）が確定した後に RC 挿入パスを実行する順序を厳守する。

## 参考文献

- `crates/mimoid-ir/src/mssa.rs`（51-64, 788-793, 823-840 行）
- `crates/mimoid-native/src/aarch64.rs`（939-1055, 1409-1515, 1618-1693, 1950-2035 行）
- [ADR 0123](0123-reclaim-runst-and-closure-heap-in-mcor.md)
- [ADR 0124](0124-haskell-inline-pragma-and-strict-let.md)
- [ADR 0125](0125-unboxed-tuples-sums-and-state-token-elimination.md)
- `peg-hs` `docs/research/2026-12-18-mimoid-parser-bottleneck.md`（優先度 5）
