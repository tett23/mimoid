# ADR 0118: Haskell TypeInfo インターフェース出力と透過的 thunk 境界の提供

Status: accepted-pending

## 文脈

`tett23/emet`（`emet ADR 0103`）は、GHC 拡張を使わない Haskell 2010 モジュールを `mimoid` 経由で直接 `import` し、Emet 側に原則として型注釈を書かせずに相互再帰まで含めて自然に動作させることを求めている。

現在の `mimoid`（`languages/haskell`）は `infer.rs` で多相型スキーム・型クラス制約を含む `TypeInfo` を推論しているものの、外部クレート（`emet`）向けに多相型インターフェースをそのまま取り出す API と、GHC 拡張を明示的に拒否する検証モード、および正格評価側（Emet）との透過的 thunk 境界ヘルパーが未整備である。

## 調査した事項

- `languages/haskell/src/lib.rs` は `cpp`, `derive`, `infer`, `lower`, `program`, `types` モジュールを公開しているが、型チェック結果（`TypeInfo`）と `FrontendCoreModule`（`MCOR`）をまとめて返す単一のライブラリ API がない。
- `languages/haskell/src/derive.rs` は `Eq`, `Ord`, `Show`, `Enum`, `Bounded` の自動導出を実装し、`languages/haskell/src/program.rs` の `BASE_LIBRARY` は `Prelude`、`Data.List`、`Data.Map.Internal`、`Data.ByteString`、`Control.Monad.ST` 等を埋め込んでいる。
- `crates/mimoid-ir/src/frontend_ir.rs` の `FrontendFunc` は消去後の単相 `FrontendValType`（`param_types`, `ret_type`）のみを保持している。

## 実装すること

1. **多相型インターフェース出力 API（`HaskellInterface`）**:
   `languages/haskell` に、コンパイル済み `FrontendCoreModule` とあわせて `infer.rs` の `TypeInfo`（公開関数の多相スキーム・型クラス制約・公開 ADT 定義）をシリアライズ可能な構造（`HaskellInterface`）として返す API を追加する。
2. **無拡張 Haskell 2010 厳格モード（`HaskellSubsetPolicy::StrictHaskell2010`）**:
   `{-# LANGUAGE ... #-}` プラグマ等の GHC 拡張および外部 C FFI（`foreign import ccall`）を検出し、エラーとして拒否する検証モードを追加する（`BASE_LIBRARY` 内部の組み込み表現を除く）。
3. **2 パス相互再帰向けの外部シンボル登録**:
   `languages/haskell` のモジュール解決・型推論に、外部（Emet 等）から提供されるシンボル型テーブルを事前注入できるフックを追加し、Haskell から Emet 関数を `import` して呼び出す相互再帰を可能にする。
4. **透過的 thunk 境界（`CoreProgram` / `frontend_ir`）**:
   正格評価の呼び出し元（Emet）が遅延評価の値を受け取り消費地点で強制できるよう、`CycleMode` / `CoreExpr::Force` に基づく境界ラップ／アンラップ補助を `mimoid-ir` に整理する。

## 実装しないこと

- GHC 固有言語拡張（`TypeFamilies`, `GADTs`, `RankNTypes`, `TemplateHaskell` 等）の実装。
- `libHSrts` に依存するランタイム機能の追加。

## 型とデータ構造

- `languages/haskell` に以下を追加する:
  - `pub enum HaskellSubsetPolicy { Standard, StrictHaskell2010 }`
  - `pub struct HaskellInterface { pub module_name: String, pub exports: Vec<HaskellExportSig>, pub data_types: Vec<HaskellDataSig> }`
  - `pub struct HaskellCompileOutput { pub interface: HaskellInterface, pub core: FrontendCoreModule }`

## 不変条件

- I1: `HaskellSubsetPolicy::StrictHaskell2010` 下で、Haskell 2010 の多相関数と `BASE_LIBRARY` を含むモジュールが `HaskellInterface` と `FrontendCoreModule` の組を返す。
- I2: `{-# LANGUAGE ... #-}` または `foreign import ccall` を含む入力は `StrictHaskell2010` 下でエラーを返す。
- I3: 外部シンボルテーブルを注入した `.hs` モジュールが外部関数を呼び出し、`FrontendCoreModule` への降下が成功する。
- I4: 生成されたサンクを含む値を境界の force 補助で消費したとき、無限リストの有限先頭取得（例: `take 5 (repeat 1)`）が停止して正しい値を返す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `idPoly :: a -> a; idPoly x = x` | 多相スキーム付き `HaskellInterface` を返す | I1 |
| `{-# LANGUAGE RankNTypes #-}` | エラーで拒否される | I2 |
| 外部シンボル `emetAdd :: Int -> Int -> Int` を注入して呼び出す `.hs` | コンパイルが通る | I3 |
| `take 5 (repeat 1)` を境界 force 補助で取り出す | `[1, 1, 1, 1, 1]` で停止する | I4 |

## 受けいれ条件

- A1: `mimoid-hs` の新設テストが `I1`〜`I4` を検証し、`cargo test --locked` が通過する。

## テスト設計

`languages/haskell/tests/adr0118.rs` に `adr0118_i1_interface_exports_polymorphic_schemes`、`adr0118_i2_strict_haskell2010_rejects_extensions`、`adr0118_i3_external_symbol_injection_for_mutual_recursion`、`adr0118_i4_transparent_thunk_boundary_terminates` を実装する。

## トレードオフ

`FrontendCoreModule` のバイナリ形式自体を多相型対応へ大きく破壊変更せず、`HaskellInterface` を併設して返すことで既存の `mimoid-ir`・他言語フロントエンドへの影響を抑える。

## 参考文献

- `tett23/emet` `docs/research/2026-12-18-haskell-import-feasibility-and-roadmap.md`
- `tett23/emet` `ADR 0103`（`mimoid` 経由での無拡張 Haskell モジュール直接 import と相互再帰）
- [languages/haskell/src/infer.rs](../../languages/haskell/src/infer.rs)
- [crates/mimoid-ir/src/frontend_ir.rs](../../crates/mimoid-ir/src/frontend_ir.rs)
