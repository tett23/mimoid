# ADR 0093: `mCore` における一般化 Evidence Passing と単発再開エフェクト最適化の統合

Status: proposed

## 文脈

[ADR 0012](0012-general-handle-branches-and-dynamic-effects.md) および [ADR 0017](0017-tail-resumptive-unit-args-and-showcase-alignment.md) により、`mimoid` は `TailResumptive` ハンドラのインライン化と越境クロージャ渡し、ならびに `GeneralCont` と `Abortive` のバウンス降下を備えている。
しかし、現行の `lower_tail_resumptive_cross_fn`（[src/mcore.rs](../../src/mcore.rs) 3030–3077 行）は越境エフェクト操作ごとに 1 個の仮引数 `__ev_<op>` を先頭へ追加する設計であるため、多数のエフェクト操作や行多相エフェクト変数 `| e` を持つ関数で仮引数数とクロージャ確保が線形に増大する。
さらに、`GeneralCont` や `Abortive` を含む越境呼び出しは操作単位の証拠渡しから切り離され、すべて `bounce_funcs`（[src/mcore.rs](../../src/mcore.rs) 1297–1370 行）の一般バウンス変換へフォールバックしている。

本 ADR は、6 言語比較調査（[調査報告](../research/2026-12-16-six-languages-comparison.md)）の Koka Generalized Evidence Passing および `emet ADR 0088` に基づき、単一の `EvidenceVector` 引数による O(1) 証拠参照と `TailResumptive` 直接呼び出し最適化を `mCore` へ統合する仕様を定める。

## 調査した事項

現行の [src/mcore.rs](../../src/mcore.rs) を調査し、次の 3 点を一次事実として確かめた。

- `lower_tail_resumptive_cross_fn`（[src/mcore.rs](../../src/mcore.rs) 3045–3054 行）は `ops` の各要素に対して `__ev_{op}` を生成して `func.params` の先頭へ連結し、`erased_params` のインデックスを `ev_count` だけずらしている。
- `rewrite_tr_evidence`（[src/mcore.rs](../../src/mcore.rs) 3079 行）と `lift_tr_evidence_closure`（[src/mcore.rs](../../src/mcore.rs) 3302 行）は、操作ごとのクロージャ変数 `CoreExpr::Var(format!("__ev_{op}"))` を直接参照しているため、行変数 `| e` の後ろに複数の未知操作が束ねられる構成を単一パラメータで表せない。
- `lower_algebraic_effects`（[src/mcore.rs](../../src/mcore.rs) 1281–1370 行）では、`info.tail_resumptive_funcs` に対する証拠渡し（1293–1295 行）と `info.bounce_funcs` に対するバウンス変換（1352–1370 行）が別経路として実装されている。

## 実装すること

### 1. 固定スロット `EvidenceVector` 表現の導入

関数が越境エフェクトを使用する場合、操作数に応じた可変個の `__ev_<op>` 引数を先頭へ並べる代わりに、単一の証拠ベクトル引数 `__ev_vec: ValType::HeapPtr` を先頭へ 1 個だけ追加する。
`EvidenceVector` はコンストラクタセル（専用内部タグ `TAG_EVIDENCE_VEC`）として構築し、モジュール内で静的に番号付けされたエフェクト行スロットまたはハンドラエントリ（`(handler_closure, marker_id)`）を保持する。
同一関数内で複数操作を呼ぶ場合も `__ev_vec` の 1 引数のみを引き回し、各 `Perform` 箇所では固定インデックスの `LoadField` によって O(1) でハンドラクロージャを取り出す。

### 2. `TailResumptive` 高速経路と一般ハンドラの統合

`Handle` の本体が同一関数内に閉じ、すべてのハンドラが `TailResumptive` である場合は、従来どおり `inline_tail_resumptive` により証拠ベクトル確保無しでインライン展開する（[ADR 0012](0012-general-handle-branches-and-dynamic-effects.md) I1 を維持する）。
越境する `TailResumptive` 操作は `__ev_vec` のスロットから取り出したクロージャを直接 `CallClosure` で呼び出し、継続捕捉を行わない。
`GeneralCont` または `Abortive` を含む越境経路では、`__ev_vec` 内の `marker_id` を既存のバウンス降下（`bounce_transform_expr`）と連携させ、動的ハンドラ探索なしで対応する `Handle` 境界へ制御を戻す。

### 3. `erased_params` および `unique_params` のインデックス整合

`__ev_vec` を仮引数の先頭へ 1 個追加する際、`CoreFunc.erased_params` および `CoreFunc.unique_params`（[ADR 0091](0091-mcore-ir-records-erasure-and-uniqueness.md)）の全インデックスを一律で `+1` だけシフトし、証拠ベクトル導入後も消去対象と一意性対象の位置がずれないようにする。

## 実装しないこと

- マルチショット継続（同一限定継続 `k` を 2 回以上 `Resume` する機能）のサポート（[ADR 0012](0012-general-handle-branches-and-dynamic-effects.md) と [ADR 0017](0017-tail-resumptive-unit-args-and-showcase-alignment.md) の単一ショット制限を維持する）。
- OS スレッドやファイバ切替を伴うランタイム実装。

## 型とデータ構造

`src/mcore.rs` のエフェクト解析結果 `EffectProgramInfo` に証拠ベクトルのスロット割当情報を追加し、`TAG_EVIDENCE_VEC` 定数を定義する。

```rust
pub const TAG_EVIDENCE_VEC: u32 = 0x4556_5643;

struct EvidenceSlot {
    op_name: String,
    slot_index: usize,
    is_tail_resumptive: bool,
}
```

## 不変条件

- I1: 同一関数内で完結する `TailResumptive` の `Handle` は `TAG_EVIDENCE_VEC` 確保や `CallClosure` を生成せず、インライン展開される。
- I2: 複数の越境 `TailResumptive` 操作を呼ぶ関数でも追加される仮引数は `__ev_vec` の 1 個だけであり、各 `Perform` は `LoadField` と `CallClosure` によって O(1) で実行される。
- I3: `GeneralCont`、`Abortive`、および `TailResumptive` が混在する越境 `Handle` と再帰呼び出しの実行結果が、単一ショット範囲ですべて既存の `mCore` 意味論と一致する。
- I4: 純粋関数（`can_perform` が空）には `__ev_vec` 引数が追加されず、また `erased_params` と `unique_params` の位置ずれが起きない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 同一関数内の `Handle`（すべて `TailResumptive`） | 証拠ベクトル確保なしでインライン展開される | I1 |
| 4 種類の越境 `TailResumptive` 操作を呼ぶ多相関数 | 追加引数は `__ev_vec` 1 個のみで、全ターゲットで正答を返す | I2 |
| `GeneralCont` と `TailResumptive` を混在させた越境再帰ハンドラ | 未捕捉エラーにならず期待値を返し、マルチショットはエラーになる | I3 |
| 純粋関数および `unique_params` 付き越境エフェクト関数 | 純粋関数は引数不変であり、越境関数は一意性インデックスが `+1` 保全される | I4 |

## 受けいれ条件

- A1: [src/mcore.rs](../../src/mcore.rs) の `lower_algebraic_effects` と `lower_tail_resumptive_cross_fn` を `EvidenceVector` 方式へ更新し、既存の `ADR 0012` および `ADR 0017` テストが全件通過する。
- A2: 新規テスト `tests/generalized_evidence_passing_adr0093.rs` に `adr0093_i1_` から `adr0093_i4_` を実装し、Wasm とホストネイティブで全件通過する。
- A3: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、[docs/specifications.md](../specifications.md) の更新、および `adr-guard` が通過する。

## テスト設計

- **TDD 手順**: 実装前に `tests/generalized_evidence_passing_adr0093.rs` へ `adr0093_i1_` から `adr0093_i4_` のテストを追加し、多操作関数で `__ev_vec` 単一引数にならないことを先に確かめる。
- **検証方法**: 降下後 `CoreProgram` の `params.len()` と `LoadField` 生成を検査し、さらに Node.js 上の Wasm 実行とホストネイティブ実行で `State` や `Reader` などの多操作エフェクトの結果を検証する。

## トレードオフ

- 単一の `EvidenceVector` セルを 1 回確保して渡すため、操作 1 個のみの越境 `TailResumptive` 関数ではクロージャ直接渡しに比べて 1 回のセル確保と `LoadField` が増える。
  しかし、操作数が多いエフェクト行や行多相関数では引数爆発とレジスタスピルを防ぎ、ネイティブ ABI と Wasm の双方で呼び出し規約を一定に保てる。

## 参考文献

- [6 言語（Haskell, Koka, Lean 4, Idris 2, Agda, OCaml 5）の言語設計と最適化の比較調査](../research/2026-12-16-six-languages-comparison.md)
- [ADR 0012: Algebraic Effects 一般継続ハンドラの分岐・複数 Perform・動的呼出対応](0012-general-handle-branches-and-dynamic-effects.md)
- [ADR 0017: TailResumptive ハンドラの余剰引数整合、ネイティブ実行権限付与、および Emet ショーケース修復](0017-tail-resumptive-unit-args-and-showcase-alignment.md)
- Xie, N., & Leijen, D. (2021). Generalized Evidence Passing for Effect Handlers. *Proceedings of the ACM on Programming Languages (ICFP)*.
