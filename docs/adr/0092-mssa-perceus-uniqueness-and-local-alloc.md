# ADR 0092: `mSSA` における Perceus 一意性インプレース更新、非脱出局所割当、および Wasm フリーリスト回収

Status: superseded [{"part":"I2 のうち、局所の構築子に対応する Dup と Drop を出さないという部分","by":["docs/adr/0174-keep-local-constructor-fields-alive.md"],"kind":"replace"},{"part":"関数の外に出ないセルを固定の領域に置くこと（--wasm-stack heap を指定した Wasm について）","by":["docs/adr/0301-suspend-deep-wasm-evaluation-to-the-heap.md"],"kind":"replace"}]

## 文脈

[ADR 0009](0009-cyclic-letthunk-and-perceus-drop.md) により、`mSSA` は `DropReuse` と `AllocReuse` による FBIP 再利用および `Dup` と `Drop` のコード生成を備えた。
しかし、現行の `mSSA` と各バックエンドは静的な一意性解析や脱出解析を持たないため、すべての `DropReuse` で実行時 `rc == 1` 分岐を発行し、また関数外へ脱出しない短命セルも常にヒープへ確保している。
さらに、6 言語比較調査（[調査報告](../research/2026-12-16-six-languages-comparison.md)）で挙げた Koka の Perceus 再利用と OCaml 5 の局所割当および一意性モード、ならびに `emet ADR 0088` の最適化を `mimoid` 側で支える必要がある。

本 ADR は、`unique_params`（[ADR 0091](0091-mcore-ir-records-erasure-and-uniqueness.md)）と関数内一意性解析を用いた分岐無しインプレース更新、非脱出束縛の局所割当、および Wasm 側 `build_rt_drop_reuse` のフリーリスト回収統合を定める。

## 調査した事項

現行コードベース（[src/mssa.rs](../../src/mssa.rs)、[src/wasm.rs](../../src/wasm.rs)、[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs)、および [src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs)）を調査し、次の 4 点を一次事実として確かめた。

- `maybe_emit_reuse`（[src/mssa.rs](../../src/mssa.rs) 1550–1567 行）は `Case` 分岐で `contains_matching_alloc`（1569–1586 行）が一致する場合のみ `SsaInst::DropReuse` を出力しており、関数引数が `unique_params` であるかどうかの情報を使わない。
- `SsaInst::DropReuse` と `SsaInst::AllocReuse`（[src/mssa.rs](../../src/mssa.rs) 119–129 行）は静的確定フラグを持たず、[src/wasm.rs](../../src/wasm.rs)（5086–5152 行）、[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs)（4143–4179 行）、および [src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs)（4039–4080 行）のすべてで、実行時 `rc == 1` 判定と `token != 0` 分岐を無条件に出力している。
- `SsaInst::AllocCon`（[src/mssa.rs](../../src/mssa.rs) 114–118 行）と `SsaInst::MakeClosure` は常にヒープ割当（Wasm の `rt_alloc` またはネイティブの `__mimoid_alloc`）へ降下し、非脱出の短命値に対するスタックやリージョン割当の区別が無い。
- Wasm ランタイムの `build_rt_drop_reuse`（[src/wasm.rs](../../src/wasm.rs) 1221–1283 行）は `rc` を 1 減算した後に `0` を返すだけであり、`build_rt_rc_adjust`（[src/wasm.rs](../../src/wasm.rs) 1285–1413 行）が持つ `freelist_base` への返却を行っていない。

## 実装すること

### 1. 静的検証済み一意性による分岐無し `AllocReuse`

`mSSA` に前方データフローの一意性解析パスを追加し、`unique_params` に含まれる仮引数および単一参照のまま消費される `AllocCon` や `AllocReuse` の出力レジスタを `unique` 集合として追跡する。
`Case` 分岐の `scrutinee` が `unique` であり分岐内で再使用されない場合、実行時の `rc == 1` 判定を伴う `DropReuse` を省略して `scrut_reg` 自体を直接 `AllocReuse`（`guaranteed_unique: true`）のトークンとして渡す。
各バックエンド（[src/wasm.rs](../../src/wasm.rs)、[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs)、[src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs)）は `guaranteed_unique == true` の `AllocReuse` に対して `token != 0` 分岐とフォールバック確保命令を生成せず、無条件のインプレース初期化のみを出力する。

### 2. 非脱出値の局所（スタック相当）割当

`mSSA` に保守的な脱出解析を追加し、関数の戻り値、`StoreField`、脱出する `AllocCon` のフィールド、他関数呼び出し（非借用引数）、および脱出する `MakeClosure` キャプチャのいずれにも渡らない `AllocCon` を非脱出と判定する。
非脱出と判定された構築は局所割当フラグ（または `AllocLocalCon`）として表し、AArch64 と x86_64 バックエンドでは関数フレーム上の固定オフセットへ配置し、Wasm バックエンドでは線形メモリ上の関数ローカル領域へ確保して `Dup` と `Drop` の発行を省略する。

### 3. Wasm `build_rt_drop_reuse` のフリーリスト返却統合

`build_rt_drop_reuse`（[src/wasm.rs](../../src/wasm.rs) 1221–1283 行）において、`rc` を 1 減算して `0` になった場合は、`build_rt_rc_adjust`（1413 行）と同じく `bin_tag` に応じて `freelist_base` へセルを返却する。

## 実装しないこと

- マルチショット継続による非線形複製（[ADR 0012](0012-general-handle-branches-and-dynamic-effects.md) および [ADR 0017](0017-tail-resumptive-unit-args-and-showcase-alignment.md) と同じく単一ショットのみを対象とする）。
- 関数境界を跨ぐ全プログラム脱出解析に基づくリージョン多相型システム（本 ADR では各関数内および既知純粋呼び出し範囲の保守的脱出解析にとどめる）。

## 型とデータ構造

`src/mssa.rs` の `SsaInst::AllocReuse` および `SsaInst::AllocCon` に静的解析結果を保持するフィールドを追加し、`OptimizationStats` へ統計カウンタを追加する。

```rust
pub enum SsaInst {
    // 既存変種は維持
    AllocCon {
        dst: VReg,
        tag: u32,
        fields: Vec<VReg>,
        is_local: bool,
    },
    AllocReuse {
        dst: VReg,
        token: VReg,
        tag: u32,
        fields: Vec<VReg>,
        guaranteed_unique: bool,
    },
}
```

## 不変条件

- I1: `guaranteed_unique == true` が設定されるのは、対象 `VReg` が `unique_params` または関数内単一所有定義に由来し、消費前に `Dup` や別名共有が一度も発生しない場合のみである。
- I2: `is_local == true` と判定された `AllocCon` は関数リターン後に生存参照が残らず、対応する `Dup` と `Drop` 命令を生成しない。
- I3: Wasm の `build_rt_drop_reuse` で `rc` が `1` から `0` に下がった非不死セルは `freelist` へ回収され、直後の同サイズ確保で再利用される。
- I4: 既存の全テストおよび [benchmarks/workloads.json](../../benchmarks/workloads.json) の `list_fbip` と `tree_fbip` で実行結果が回帰せず、確保回数またはコードサイズが改善または同等以下になる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `unique_params = {0}` のリストに対する `map` と共有リストに対する `map` | 前者は `guaranteed_unique: true` で分岐無し更新し、後者は既存セルを破壊しない | I1 |
| ループ内で生成され即時分解される一時ペア `Pair a b` と戻り値に返る `Pair a b` | 前者は `is_local: true` でヒープ確保ゼロとなり、後者は `is_local: false` でヒープ確保される | I2 |
| Wasm で `rc == 2` のセルに対する `DropReuse` 後の同サイズ `AllocCon` | 1 回目の `DropReuse` で `rc == 1` となり、2 回目の `Drop` 後に `freelist` から再利用される | I3 |

## 受けいれ条件

- A1: [src/mssa.rs](../../src/mssa.rs) に一意性解析と脱出解析を実装し、[src/wasm.rs](../../src/wasm.rs)、[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs)、および [src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs) で分岐無し `AllocReuse` と局所割当、および Wasm フリーリスト回収を実装する。
- A2: 新規テスト `tests/mssa_perceus_uniqueness_adr0092.rs` に `adr0092_i1_` から `adr0092_i4_` を実装し、Wasm とホストネイティブで全件通過する。
- A3: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、[docs/specifications.md](../specifications.md) の更新、および `adr-guard` が通過する。

## テスト設計

- **TDD 手順**: 実装前に `tests/mssa_perceus_uniqueness_adr0092.rs` へ `adr0092_i1_` から `adr0092_i4_` を追加し、`guaranteed_unique` と `is_local` が未実装で失敗することを先に確かめる。
- **検証方法**: 生成された `SsaFunc` の命令列と `OptimizationStats` を検査するとともに、Node.js 上の Wasm 実行およびホストネイティブ実行で共有時の非破壊性と再利用ヒット数を検証する。

## トレードオフ

- 関数内の保守的脱出解析に限定することで静的解析の計算量を関数サイズに対して線形付近に抑えられる一方、関数を跨いで借用される一時値は引き続きヒープ割当となる。

## 参考文献

- [6 言語（Haskell, Koka, Lean 4, Idris 2, Agda, OCaml 5）の言語設計と最適化の比較調査](../research/2026-12-16-six-languages-comparison.md)
- [ADR 0009: 循環 LetThunk、テール保持 FBIP 再利用、および Perceus 参照カウント解放](0009-cyclic-letthunk-and-perceus-drop.md)
- [ADR 0091: `mcore-ir` における行多相レコード表現、QTT 消去契約、および線形一意性注釈の追加](0091-mcore-ir-records-erasure-and-uniqueness.md)
- Reinking, A., Xie, N., de Moura, L., & Leijen, D. (2021). Perceus: Garbage Free Reference Counting with Reuse. *PLDI 2021*.
