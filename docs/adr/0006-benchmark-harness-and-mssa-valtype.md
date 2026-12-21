# ADR 0006: 回帰ベンチマーク基盤と mSSA 値種別（ValType）の導入

Status: superseded [{"part":"不変条件 I5 における cyclic_ones の扱い","by":["docs/adr/0009-cyclic-letthunk-and-perceus-drop.md"],"kind":"replace"}]

## 文脈

これまでの [ADR 0002](0002-emet-wasm-poc.md)、[ADR 0003](0003-tier1-build-targets.md)、および [ADR 0004](0004-auto-trampoline-fallback.md) により、Emet の構造的コンパイル通過と 7 つの第 1 級ターゲットへのバイナリ生成、さらに非末尾再帰の自動スタック安全化が整った。
しかし、今後の最適化（ネイティブレジスタ割り付け、インライン展開、LICM、CSE、および Perceus 参照カウント解放）を導入するにあたり、効果と回帰を同じワークロードで継続測定する基盤がリポジトリ内に存在しない。
また、`mSSA` の仮想レジスタ（`VReg`）とデータ型コンストラクタが静的値種別を持たないため、後続の Perceus 実装でスカラー即値とヒープポインタを区別する基盤が欠けている。

本 ADR では、[最適化評価の調査報告](../research/ir-optimization-and-mold-evaluation.md)で提案した導入順の 1 段目として、7 ワークロードを用いる回帰ベンチマーク基盤と、保守的かつ健全な `mSSA` 値種別（`ValType`）の設計を定める。

## 調査した事項

現行コードベース（`main` コミット `f4269ab` 時点）を調査し、次の 5 点を一次事実として確認した。

- [src/builtins.rs](../../src/builtins.rs)（3–8 行）の `CtorInfo` は `tag: u32`、`arity: usize`、`field_names: Vec<String>` だけを持ち、コンストラクタ引数が即値かヒープ参照かを表す型情報を持たない。
- [src/mcore.rs](../../src/mcore.rs)（307–324 行）の `Decl::Data` 低下処理はフィールド名だけを抽出し、`ConDecl.fields[i].ty`（`TypeExpr`）の情報を破棄している。同ファイル（349–351 行、364 行）では `Decl::Sig` を型クラス単相化用に参照するものの `CoreFunc` へ引数の値種別を引き継がず、`Decl::TypeAlias` も展開せず素通りしている。
- [src/mssa.rs](../../src/mssa.rs)（21–30 行、250–318 行）の `SsaFunc` は `num_vregs: usize` を持つだけで、`VReg` ごとの値種別配列を持たない。結果として [src/wasm.rs](../../src/wasm.rs)（1942 行）、[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs)（1351 行）、および [src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs)（1306 行）では `SsaInst::Dup` と `SsaInst::Drop` が空処理のまま残っている。
- [docs/budgets.md](../../docs/budgets.md)（1–5 行）および [bin/check-ci-budget](../../bin/check-ci-budget)（5–20 行）では、`GitHub Actions CI` の単一行（`rows == 1`）を前提に経過秒数 `<= 300` を検査しており、[.github/workflows/ci.yml](../../.github/workflows/ci.yml)（66–69 行）の `changes` ジョブでは文書専用変更時にも `bin/check-ci-budget` が走る。
- [Cargo.toml](../../Cargo.toml)（1–9 行）の `[dependencies]` は空であり、[.github/workflows/ci.yml](../../.github/workflows/ci.yml)（98–115 行）は全 7 つの第 1 級ターゲットに対して `cargo check --workspace --locked --all-targets` を実行する。そのため、外部クレート追加やターゲット非互換コードを含むベンチマーク専用クレートはそのまま置けない。

## 実装すること

本 ADR では、外部クレート依存を増やさずに既存 7 ターゲットのビルド制約を保ったまま、値種別基盤とベンチマーク基盤の 2 点を実装する。

### 1. `ValType` 定義とデータ型および関数シグネチャからの伝播

[src/builtins.rs](../../src/builtins.rs) に、値表現の静的区分を表す `ValType` 列挙型を追加し、`src/lib.rs` からも参照できるよう公開する。

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ValType {
    Scalar,
    HeapPtr,
    SmallInt,
    Unknown,
}
```

各バリアントの意味と保持方針は次のとおりとする。

- **`Scalar`**: 非ボックス化の 64 ビット即値（`Int`、`Bool`、`Char`、`()`、`Unit`、タグ値、比較または算術演算結果、`DropReuse` トークン）を表す。参照カウント増減や再帰解放の対象外であることを示す。
- **`HeapPtr`**: 参照カウント付きヒープ領域への 64 ビットポインタ（`AllocCon`、`AllocReuse`、`MakeClosure`、`ConstStr`、`String`、`Tuple`、関数型、および既知代数的データ型）を表す。
- **`SmallInt`**: [仕様案](../research/backend-specification-draft.md)が定める最下位ビットタグ付き整数および有理数ハイブリッド表現（`ExactInt`、`ExactRat`）向けに予約する値種別とする。本 ADR の時点では現行 Emet パイプラインは多倍長セルを生成しないが、将来の多倍長および有理数拡張に備えて `TypeExpr::Con` の `"ExactInt"` と `"ExactRat"` に対応づける。
- **`Unknown`**: 多相型変数（`TypeExpr::Var`）、型不明引数、未解決の型名、および異なる確定型が合流する値を表す。安全側としてヒープポインタの可能性を排除しない。

コンストラクタおよびモジュール内での型抽出では、誤分類による不正メモリアクセスを防ぐため保守的健全性を優先する。

- `CtorInfo`（[src/builtins.rs](../../src/builtins.rs)）に `pub field_types: Vec<ValType>` を追加し、`default_ctors()` では `Cons` のフィールドを `[ValType::Unknown, ValType::HeapPtr]`、`Just` / `Left` / `Right` を `[ValType::Unknown]` のように組み込み仕様に沿って初期化する。
- [src/mcore.rs](../../src/mcore.rs) の `elaborate_and_optimize` 冒頭で、モジュール内の `Decl::Data` 名集合と `Decl::TypeAlias` 写像を収集したうえで、`TypeExpr` から `ValType` への写像を行う。`"Int"`、`"Bool"`、`"Char"`、`"()"`、`"Unit"` を `Scalar`、`"ExactInt"` と `"ExactRat"` を `SmallInt`、`"String"`、既知 `Decl::Data` 名、`TypeExpr::Fun`、`TypeExpr::Pi`、および `TypeExpr::Tuple` を `HeapPtr` とする。`TypeAlias` は循環参照上限を設けて展開し、`TypeExpr::Refine` と `TypeExpr::Named` は基底型を再帰判定する。未知の `TypeExpr::Con` 名や `TypeExpr::Var`、および `TypeExpr::Expr` は `Unknown` にフォールバックし、未解決名を安易に `HeapPtr` 扱いしない。
- `CoreFunc`（[src/mcore.rs](../../src/mcore.rs)）に `pub param_types: Vec<ValType>` と `pub ret_type: ValType` を追加し、`Decl::Sig` の型（`TypeExpr::Fun` と `TypeExpr::Pi`）を左から `params.len()` 個分解して設定し、残余を `ret_type` とする（引数が足りない場合は不足分と戻り値を `Unknown` とする）。`run_phase1_passes` による依存引数除去（1800–1816 行）や CPS 変換（`__cps` や `__tramp_k_*`）およびラムダリフティングで仮引数を増減する箇所は、`param_types` の長さも常に `params.len()` と一致させる。

### 2. `mSSA` における `VReg` 型推論（`infer_vreg_types`）

[src/mssa.rs](../../src/mssa.rs) の `SsaFunc` に `pub vreg_types: Vec<ValType>` および `pub ret_type: ValType` を追加し、`lower_to_ssa` および `lower_trampolines` を通過したすべての関数について `vreg_types.len() == num_vregs` を満たすよう構築する。

各 `VReg` の初期種別設定と CFG 不動点伝播は、半束（join-semilattice）に基づいて実行する。

1. **関数入口および命令生成時**: 関数の仮引数には `CoreFunc.param_types`（自己末尾ループ変換時のループ仮引数にも同値）を設定し、`Case` の `LoadField { dst, index, .. }` には該当 `CoreAlt.ctor_name` に対応する `CtorInfo.field_types.get(index)` を設定する。
2. **命令出力則（決定論的分類）**: `ConstInt`、`ConstBool`、`BinOp`、`UnOp`、`LoadTag`、`ClosureFlags`、および `DropReuse` の出力は `Scalar` とする。`AllocCon`、`AllocReuse`、`MakeClosure`、および `ConstStr` の出力は `HeapPtr` とする。`Builtin` は既知組み込みの戻り値型（`List.range` と `List.reverse` は `HeapPtr`、`List.length`、`List.isEmpty`、および `String.length` は `Scalar`、その他は `Unknown`）を設定し、`Call` は自モジュール内対象関数の `ret_type` を参照する（未解決時は `Unknown`）。
3. **データフロー合流（ブロック引数と分岐）**: 推論作業中は未到達状態を `Option<ValType>::None`（ボトム）で表し、`Copy`、`Select`（両枝の一致判定）、および `Br` / `CondBr` がブロック仮引数へ渡す実引数から値を合流させる。結合則 `join(Some(a), Some(b))` は `a == b` のとき `Some(a)`、異なるとき `Some(ValType::Unknown)` を返す。これにより、不変スカラーや不変ポインタを運ぶループ引数が過度に `Unknown` へ退化するのを防ぐ。

さらに、`OptimizationStats` に `mSSA` 全体で分類した `scalar_vregs`、`heap_ptr_vregs`、`small_int_vregs`、および `unknown_vregs` の集計フィールド（または互換統計項目）を追加し、`--stats` およびテストから観測できるようにする。
また、`SsaProgram` の `--dump-mssa` 出力先頭の関数定義行で各 `VReg` の `ValType` を確認できるようにする。

### 3. 回帰ベンチマーク基盤（共通 7 ワークロード、計測ハーネス、初期スナップショット）

`benchmarks/` ディレクトリを新設し、[最適化評価の調査報告](../research/ir-optimization-and-mold-evaluation.md)で用いた 7 種類の計算パターンを再現する共通入力と計測ドライバを格納する。

| ワークロード | 構成要素と対象規模 | 配置ファイル | 本 ADR 時点の扱い |
| --- | --- | --- | --- |
| `sum_loop` | 純粋算術自己末尾再帰（500 万回） | `benchmarks/workloads.emet` | 正常コンパイルおよび実行計測 |
| `licm_loop` | ループ不変式と小関数呼出し（500 万回） | `benchmarks/workloads.emet` | 正常コンパイルおよび実行計測 |
| `tree_fbip` | 深さ 10 の二分木非末尾再帰変換（50 回） | `benchmarks/workloads.emet` | 正常コンパイルおよび実行計測 |
| `non_tail` | 50,000 段非末尾再帰と小関数呼出し | `benchmarks/workloads.emet` | 正常コンパイルおよび実行計測 |
| `lazy_unused` | 未使用分岐に重い計算を置く条件付きサンク | `benchmarks/workloads.emet` | 正常コンパイルおよび実行計測 |
| `list_fbip` | 1,000 要素リストの末尾再帰反転写像（200 回） | `benchmarks/workloads.emet` | 正常コンパイルおよび実行計測 |
| `cyclic_ones` | 循環 `where` リスト `ones = ICons 1 ones` 走査 | `benchmarks/cyclic_ones.emet` | 循環 `LetThunk` 未実装のためコンパイル失敗を期待値として隔離検証 |

外部パーサ `emet-parse` がない環境でも `cargo test` が動作するよう、各 `.emet` から事前生成した `benchmarks/workloads.json` と `benchmarks/cyclic_ones.json` を同梱する。
あわせて、[src/native/mod.rs](../../src/native/mod.rs) に AArch64 の 4 バイト固定長機械語セクションから総命令数、メモリアクセス命令数（ロードおよびストア）、および分岐命令数を数える純粋 Rust の静的計量関数（`NativeCodeMetrics` 等）を追加し、バイト長や `OptimizationStats` と併せて決定的指標を算出できるようにする。

実機および Node.js での実行時間とメモリ消費量を計測するため、`benchmarks/driver.c`、`benchmarks/driver.js`、および統合スクリプト `scripts/run-benchmarks.sh` を配置する。
`benchmarks/driver.c` は 8 段階サイズ別フリーリストを備えた計測用 `calloc`/`free` と `CLOCK_MONOTONIC` タイマーを備え、`--quick`（小規模入力による高速検査）とフル計測の両方を切り替え可能にする。
また `scripts/run-benchmarks.sh` はネイティブ `.o`（ホスト環境がサポートする場合）と `wasm32-unknown-unknown` `.wasm` をビルドして実測値を出力する。

本 ADR の実装完了時には、現行最適化導入前の基準値（V0 相当）を `scripts/run-benchmarks.sh` で採取し、標準ディレクトリ `docs/benchmarks/` に初期ベースラインスナップショットを 1 件記録する。

## 実装しないこと

- `SsaInst::Dup`、`SsaInst::Drop`、`DropReuse`、および `AllocReuse` における参照カウント増減やフリーリスト解放の実コード出力（V3 相当の後続 ADR で導入する）。
- ネイティブレジスタ割り付け（V1）、`mCore` 小関数インライン展開とサンク沈降および `mSSA` 投機的 LICM/CSE（V2）、循環 `LetThunk` と `StoreField`（V4）の実装。
- [docs/budgets.md](../../docs/budgets.md) への性能予算行の追加。現行 [bin/check-ci-budget](../../bin/check-ci-budget) が `rows == 1` を必須としており、かつ文書専用変更の `changes` ジョブでも実行されるため、性能予算の CI 組み込みは予算検査機構を整理する別 ADR で検討する。
- [tests/](../../tests) や [src/](../../src) から `docs/` 配下ファイルを参照する処理（`scripts/ci/docs-refs.sh` の `BUILD_DOCS` 対象を不要に増やさないため、ベンチマーク入力は `benchmarks/` に限定する）。

## 不変条件

- I1: モジュールの `Decl::Data` 定義および既知組み込み定義は `CtorInfo.field_types` へ保存され、既知スカラー型（`Int`、`Bool`、`Char`、`Unit`、`()`）のフィールドは `ValType::Scalar`、既知代数的データ型と関数型と `String` のフィールドは `ValType::HeapPtr`、`"ExactInt"` と `"ExactRat"` は `ValType::SmallInt`、型変数および未解決型は `ValType::Unknown` として記録される。
- I2: すべての `SsaFunc` は変換完了後に `vreg_types.len() == num_vregs` を満たし、`ConstInt`、`ConstBool`、`BinOp`、`UnOp`、`LoadTag`、`ClosureFlags`、および `DropReuse` の出力レジスタは `ValType::Scalar`、`AllocCon`、`AllocReuse`、`MakeClosure`、および `ConstStr` の出力レジスタは `ValType::HeapPtr` に分類される。
- I3: 異なる確定型（たとえば `ValType::Scalar` と `ValType::HeapPtr`）が `Select` または制御フロー合流ブロック引数で合流した場合、合流先レジスタの `ValType` は必ず `ValType::Unknown` になり、単調かつ健全な推論結果を保つ。
- I4: `CoreFunc` の仮引数数変更を伴うパス（依存引数消去、CPS 変換、ラムダリフティング）を通過しても `core_func.param_types.len() == core_func.params.len()` が崩れず、全関数で静的型伝播と出力コード生成が一致する。
- I5: 回帰ベンチマーク基盤の `benchmarks/workloads.json`（6 ワークロード：`sum_loop`、`licm_loop`、`tree_fbip`、`non_tail`、`lazy_unused`、`list_fbip`）は全 7 つの第 1 級ターゲットでエラーなくコンパイルでき、`benchmarks/cyclic_ones.json` は循環 `LetThunk` 未実装の間は構造化エラー `CompileError` を返しパニックしない。
- I6: [Cargo.toml](../../Cargo.toml) の外部依存ゼロ制約（`[dependencies]` が空）と全 7 ターゲットでの `cargo check --workspace --locked --all-targets` 通過が維持され、[bin/check-ci-budget](../../bin/check-ci-budget) および CI 300 秒予算を損なわない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| スカラーフィールドと自己再帰フィールドを持つ `data IList = INil \| ICons Int IList` | `INil.field_types` が空、`ICons.field_types` が `[Scalar, HeapPtr]` となる | I1 |
| `TypeAlias` 経由および未知外部コンストラクタ名を含む `Decl::Data` | `TypeAlias` 先が既知スカラーなら `Scalar`、未解決名および型変数 `a` は `Unknown` となり誤って `HeapPtr` にされない | I1 |
| ループ不変の `Int` 引数を引き回す自己末尾再帰 `sum_loop` | `vreg_types.len() == num_vregs` かつカウンタと累算器のブロック引数が `Scalar` と推論される | I2, I3 |
| 同一ブロックへ片方が `ConstInt`、他方が `AllocCon` を渡す合流分岐 `CondBr` | 合流先ブロック仮引数の `ValType` が `Unknown` へ落ちる | I3 |
| 消去対象依存引数を含む関数および自動 CPS 変換対象となる非末尾再帰関数 | `param_types.len() == params.len()` が一致しコンパイルが成功する | I4 |
| `benchmarks/workloads.json` と `benchmarks/cyclic_ones.json` | 6 ワークロードは全 7 ターゲットへコンパイル成功し、Wasm およびホスト実行で期待値を返す。`cyclic_ones` はパニックせず未定義変数エラーを返す | I5 |
| 空 `[dependencies]` での 7 ターゲット検査および `sh bin/check-ci-budget` | 全ターゲットでビルドが通り既存テスト群に回帰が出ない | I6 |

## 受けいれ条件

- A1: `tests/benchmark_and_valtype_adr0006.rs` に `adr0006_i1_...` から `adr0006_i6_...` までのテストを実装し、データ型フィールド抽出、未知型安全側フォールバック、合流時 `Unknown` 化、CPS および依存消去整合、7 ワークロードの静的コンパイルおよび計量、および `--quick` 実行結果がすべて通過する。
- A2: `sh scripts/run-benchmarks.sh --quick` がワークロード 6 種の Wasm（Node.js 検証）およびホストネイティブ実機（またはオブジェクト計量）で正常終了し、フル計測結果のベースライン文書が `docs/benchmarks/` 配下に記録されている。
- A3: `cargo fmt --all -- --check`、`cargo clippy --workspace --locked --all-targets -- -D warnings`、`cargo test --workspace --locked --all-targets`、全 7 ターゲットの `cargo check`、`sh scripts/ci/docs-refs.sh`、`sh scripts/ci/test.sh`、および `adr-guard` がすべて成功する。

## テスト設計

- **TDD 手順**: 実装前に `tests/benchmark_and_valtype_adr0006.rs` へ `adr0006_i1_...` から `adr0006_i6_...` のテストと `benchmarks/` のワークロード参照を追加し、`ValType` API 未定義およびワークロード不在によりコンパイルエラーまたはテスト失敗となることを確認してから、`src/builtins.rs`、`src/mcore.rs`、`src/mssa.rs`、`src/lib.rs`、および `benchmarks/` を実装する。
- **I1–I4（値種別と型推論の検証）**: テスト内で `mcore::elaborate_and_optimize` と `mssa::lower_to_ssa` の出力を直接検査し、`CtorInfo.field_types`、`SsaFunc.vreg_types`、`OptimizationStats` 集計値、および `--dump-mssa` テキスト出力が期待どおりであることを検証する。
- **I5–I6 と A2（ベンチマーク基盤の自動および手動検証）**: `cargo test` 内で 6 ワークロード（小入力）の Wasm 実行（`node` 利用可能時）および全 7 ターゲット向けバイナリサイズと静的 ARM64 命令集計（既知の機械語命令集計ヘルパによる決定的値検証）を確認し、最後に手元環境で `sh scripts/run-benchmarks.sh` をフルスケール実行して `docs/benchmarks/` へ基準スナップショットを記録する。

## トレードオフ

- **ベンチマークの 2 層分離と `docs/budgets.md` 非追加**: 実行時間の絶対値を CI の `docs/budgets.md` へ直接入れると、共有ランナー上の時間揺らぎや `bin/check-ci-budget` の `rows == 1` 制約と衝突する。そのため、本 ADR では決定的な静的指標（コンパイル成功、コードサイズ、命令数、レジスタ種別数）を Rust テストで継続監視し、壁時計時間と詳細ヒープ計測は `scripts/run-benchmarks.sh` と `docs/benchmarks/` スナップショットへ分離する方針を採る。
- **`SmallInt` の先行予約と保守的 `Unknown` 判定**: 現段階では `ExactInt` と `ExactRat` の実行時表現をまだ切り替えていないが、型格子に `SmallInt` を含めておくことで、後続の Perceus 実装（V3）および多倍長拡張（[ロードマップ](../roadmap.md)）時に `SsaFunc.vreg_types` の構造を作り直さずに済む。また、未解決型名を安易に `HeapPtr` とせず `Unknown` へ倒す設計は、一部の最適化機会（即値除去の取りこぼし）と引き換えにポインタ誤解釈によるメモリ破壊を確実に防ぐ。

## 参考文献

- [IR 設計と高速化最適化および `mold` ライブラリ利用の試作評価](../research/ir-optimization-and-mold-evaluation.md)
- [`mimoid` 最適化コンパイラバックエンド仕様案](../research/backend-specification-draft.md)
- [ADR 0001: docs/ のみ変更時の Rust 検査省略と CI 時間予算 300 秒の導入](0001-ci-docs-only-and-time-budget.md)
- [ADR 0002: Emet 向け WebAssembly コンパイラバックエンド PoC の構築](0002-emet-wasm-poc.md)
- [ADR 0004: 末尾再帰最適化不可時の自動トランポリン変換](0004-auto-trampoline-fallback.md)
