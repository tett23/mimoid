# ADR 0091: `mcore-ir` における行多相レコード表現、QTT 消去契約、および線形一意性注釈の追加

Status: accepted

## 文脈

6 言語比較調査（[調査報告](../research/2026-12-16-six-languages-comparison.md)）を受けて、`emet` は行多相レコードと `DerivingVia`（`emet ADR 0086`）および数量型 QTT の `0` / `1` / `ω`（`emet ADR 0087`）の起案を進めている。
一方、`mimoid` のフロントエンド境界である `mcore-ir`（[src/frontend_ir.rs](../../crates/mimoid-ir/src/frontend_ir.rs)）と `mCore`（[src/mcore.rs](../../src/mcore.rs)）は、位置指定のコンストラクタ（`MakeCon` と `Case`）および `assumes` に紐づく `erased_params` のみを備えており、行多相レコードのラベル駆動アクセス、一般の QTT `0` 消去、および QTT `1` に対応する静的線形一意性契約を直接受け取れない。

本 ADR は、`emet` を含む 6 言語フロントエンドが `mcore-ir v2` 経由で安全かつ高効率に降下できるよう、行多相レコード表現、`erased_params` の一般消去契約、および `unique_params` 注釈を `mcore-ir` と `mCore` に定義する。

## 調査した事項

現行コードベース（[src/frontend_ir.rs](../../crates/mimoid-ir/src/frontend_ir.rs) および [src/mcore.rs](../../src/mcore.rs)）を調査し、次の 4 点を一次事実として確かめた。

- `FrontendCoreModule` と `FrontendFunc`（[src/frontend_ir.rs](../../crates/mimoid-ir/src/frontend_ir.rs) 58–78 行）は `erased_params: BTreeSet<usize>` を持つが、線形性や一意性を表すパラメータ注釈（`unique_params` 等）を持たない。
- `MCORE_BIN_KNOWN_FLAGS_V2`（[src/frontend_ir.rs](../../crates/mimoid-ir/src/frontend_ir.rs) 14–23 行）は 5 ビット（`0x0001` から `0x0010`）を使用しており、上位ビットに拡張フラグを追加できる。
- `erase_unused_dependent_params`（[src/mcore.rs](../../src/mcore.rs) 9084–9102 行）は、`func.assumes` に `GtZero`、`GeZero`、または `NeZero` が出現する未使用パラメータだけを `func.erased_params` へ追加している。
  そのため、フロントエンドが `erased_params` を直接指定しても、`strip_erased_call_args`（[src/mcore.rs](../../src/mcore.rs) 1041–1066 行）は `CoreExpr::App` だけを対象としており、`CoreExpr::Closure` による部分適用や関数値捕捉時の引数整合を持たない。
- `FrontendExpr`（[src/frontend_ir.rs](../../crates/mimoid-ir/src/frontend_ir.rs) 104–170 行）には、ラベル名でフィールドを射影、拡張、または更新する構造的レコード専用の式変種が存在しない。

## 実装すること

### 1. `mcore-ir` への行多相レコード式の追加

`FrontendExpr` と `CoreExpr` に、構造的レコードの構築（`RecordMake`）、射影（`RecordGet`）、および非破壊更新または拡張（`RecordSet`）を追加する。
各ノードはソート済みラベル列または単一ラベル名を保持し、型検査済みフロントエンドが具体的な全ラベル集合を静的に決定できる場合は既知オフセットの `MakeCon` および `LoadField` へ `mCore` 降下時に簡約する。
行変数 `| r` を含み実行時レイアウトが多相な関数に対しては、ラベルハッシュ順の `(label_id, value)` ペア配列セルとして表現し、O(log N) 二分探索またはインラインキャッシュ付き射影ヘルパーへ降下する。

### 2. QTT `0` 消去パラメータ契約の一般化

`FrontendFunc.erased_params` を `func.assumes` の有無にかかわらず第一級の実行時消去契約として受理し、`lower_frontend_core` 時に消去対象パラメータが関数本体内で値として参照されていないことを検証する。
参照が残っている場合は、パニックせず構造化エラー（`LowerError`）を返す。
さらに `run_phase1_passes`（[src/mcore.rs](../../src/mcore.rs) 975–1011 行）では、`erased_params` 除去後のインデックスを空集合へ初期化し、`strip_erased_call_args` が `CoreExpr::Closure` のラッパー生成時にも消去位置を省くように拡張する。

### 3. QTT `1` と一意性モードのための `unique_params` 契約

`FrontendFunc` と `CoreFunc` に `pub unique_params: BTreeSet<usize>` を追加し、呼び出し元が参照カウント `1` の所有値を渡すパラメータ位置をフロントエンドが明示できるようにする。
`mcore-ir v2` バイナリ形式には `MCORE_BIN_FLAG_UNIQUE_V2`（`0x0020`）を追加し、既存 `v1` とフラグ未設定の `v2` 入力では空集合として後方互換を保つ。

## 実装しないこと

- `mimoid` 本体への型推論器や QTT 数量検査器の組み込み（数量検査と行単一化は `emet` や Idris 2 など各フロントエンドの責務とする）。
- レコードフィールド名の実行時リフレクションや動的文字列キーによる任意ハッシュマップ化（ラベルはコンパイル時に整数 `SymId` へインターンする）。

## 型とデータ構造

`src/frontend_ir.rs` の `FrontendFunc` および `FrontendExpr` に次のフィールドと変種を追加する。

```rust
pub const MCORE_BIN_FLAG_UNIQUE_V2: u16 = 0x0020;

pub struct FrontendFunc {
    pub name: String,
    pub is_pub: bool,
    pub params: Vec<String>,
    pub param_types: Vec<FrontendValType>,
    pub ret_type: FrontendValType,
    pub constraints: Vec<String>,
    pub erased_params: BTreeSet<usize>,
    pub unique_params: BTreeSet<usize>,
    pub assumes: Vec<ConstraintPred>,
    pub body: FrontendExpr,
}

pub enum FrontendExpr {
    // 既存変種は維持
    RecordMake {
        fields: Vec<(String, FrontendExpr)>,
    },
    RecordGet {
        record: Box<FrontendExpr>,
        label: String,
    },
    RecordSet {
        record: Box<FrontendExpr>,
        label: String,
        value: Box<FrontendExpr>,
    },
}
```

## 不変条件

- I1: `RecordMake`、`RecordGet`、および `RecordSet` を含む `FrontendCoreModule` は、閉じた具体レコードでも行多相関数経由のレコードでも元のレコードを破壊せず期待するフィールド値を返す。
- I2: `erased_params` に指定されたパラメータが関数本体で実行時参照される入力は `LowerError` で拒否され、参照されない入力は `App` と `Closure` の双方で引数が消去される。
- I3: `unique_params` の範囲外インデックスは `LowerError` で拒否され、`MCORE_BIN_FLAG_UNIQUE_V2` 未設定の既存 `v1` および `v2` バイナリは変更なしで読み込める。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `{ x = 1, y = 2 }` に対する `RecordGet("x")` と `RecordSet("y", 9)` | `1` を返し、更新後のレコードは `y == 9` かつ元のレコードは `y == 2` を保つ | I1 |
| `erased_params = {0}` で本体に `Var(p0)` を含む関数と含まない関数 | 前者は `LowerError` となり、後者は `App` と `Closure` 呼び出しの双方で第 0 引数が消去される | I2 |
| `unique_params = {5}`（`params.len() == 1`）および既存の `MCORE_BIN_FLAG_UNIQUE_V2` 無しバイナリ | 前者は境界エラーとなり、後者は `unique_params` 空集合として成功する | I3 |

## 受けいれ条件

- A1: [src/frontend_ir.rs](../../crates/mimoid-ir/src/frontend_ir.rs) と [src/mcore.rs](../../src/mcore.rs) にレコード 3 変種、`erased_params` 検証と `Closure` 整合、および `unique_params` のシリアライズと検証を実装する。
- A2: 新規テスト `tests/mcore_ir_records_erasure_adr0091.rs` に `adr0091_i1_` から `adr0091_i3_` を実装し、全 7 ターゲットチェックと Wasm およびネイティブ実行が通過する。
- A3: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、[docs/specifications.md](../specifications.md) の更新、および `adr-guard` が通過する。

## テスト設計

- **TDD 手順**: 実装前に `tests/mcore_ir_records_erasure_adr0091.rs` へ `adr0091_i1_` から `adr0091_i3_` のテストを追加し、未実装による失敗を先に確かめる。
- **検証方法**: 構造的レコードの射影、拡張、更新を行多相関数経由で実行し、Wasm（Node.js）とホストネイティブの結果が一致すること、ならびに不正な `erased_params` と `unique_params` が `LowerError` になることを検証する。

## トレードオフ

- `RecordMake` 等の専用式を `mcore-ir` に追加するとバイナリ形式と各パスに 3 変種分の分岐が増える一方、フロントエンドがレコードレイアウトの決定と単相化の詳細を背負わずに済み、Koka や `emet` の行多相レコードを直接表現できる。

## 参考文献

- [6 言語（Haskell, Koka, Lean 4, Idris 2, Agda, OCaml 5）の言語設計と最適化の比較調査](../research/2026-12-16-six-languages-comparison.md)
- [ADR 0011: フロントエンド非依存 mCore 入力契約（mcore-ir v1）と Emet 降下境界の分離](0011-frontend-core-ir-boundary.md)
- [ADR 0016: バイナリ形式 mcore-ir の採用、mcore-ir JSON の破棄、およびクレート直接入力 API の整備](0016-binary-mcore-ir-and-crate-api.md)
