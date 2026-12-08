# OCaml 5・F#・Koka の PoC 実装による接続方式と実行性能の実測評価

本文書は、[ADR 0012](../adr/0012-general-handle-branches-and-dynamic-effects.md) と [ADR 0013](../adr/0013-aarch64-obj-trampoline-perceus-crash-fix.md) の実装後に、OCaml 5 の再検証と並行して F# 8（.NET 8.0）および Koka 3.2.9 の `mcore-ir v1` PoC を構築し、3 言語のフロントエンド接続性と実行性能を比較評価した結果である。

## 評価の対象と 3 言語の接続方式

前回の [OCaml 5 の PoC 実装による mcore-ir v1 と Algebraic Effects の実測評価](ocaml5-poc-evaluation.md) で判明した `If` 分岐内 `Perform` 未対応と ARM64 `--emit obj` 上の CPS クラッシュを解消した `main`（`b26ea1e`）を用い、リポジトリ外の作業領域に 3 言語それぞれの `mcore-ir v1` 変換器を用意して検証した。
実験環境は Apple Silicon（`aarch64-apple-darwin`）、OCaml 5.5.2、.NET SDK 8.0.428（F#）、Koka 3.2.9、Node.js（WebAssembly 実行）、および Apple `clang -O2` である。

1. **OCaml 5.5.2（`compiler-libs` `Lambda` IR 接続）**: `Translmod.transl_implementation` に `Simplif.simplify_lambda` を適用した後の `Lambda` IR から `mcore-ir v1` JSON を生成する。`Deep.match_with`、`Deep.continue`、`Pperform` を直接 `Handle`、`Resume`、`Perform` へ写像し、[ADR 0012](../adr/0012-general-handle-branches-and-dynamic-effects.md) 前には失敗していた分岐内 `abort_effect` と、`--emit obj` 出力での `sum_non_tail` および `tree_bench` を再計測した。
2. **F# 8 / .NET 8.0（`FSharp.Quotations` リフレクション接続）**: 追加 NuGet 依存ゼロで、`[<ReflectedDefinition>]` 属性を付与したモジュール・型から `Expr.TryGetReflectedDefinition` とリフレクションで式木を取得し、`FSharpToMCore.fsx` で `mcore-ir v1` JSON（`bench_fs.mcore.json`、`9.6K`）へ変換する。`UnionCaseTest` と `PropertyGet` の `IfThenElse` 連鎖を網羅的 `Case` へ復元し、コンピュテーション式 `MaybeBuilder`（`Bind` と `Return`）のクロージャおよびタプル引数もそのまま `MakeCon`、`Case`、`Closure`、`CallClosure` へ写像した。
3. **Koka 3.2.9（`--showicore` Core IR 接続）**: `koka --showicore` が証拠渡し変換前に出力する初期 Core（`bench.icore.txt`）を `koka_icore_to_mcore.py` でパースして `mcore-ir v1` JSON（`bench_koka.mcore.json`、`7.4K`）へ変換する。`@handle`、`clause-controlN`、`resume`、およびユーザー効果呼び出しを `Handle`、`Resume`、`Perform` へ写像し、関数境界と条件分岐を越えて `ask()` を呼ぶ `abort-cross(flag)` を含めた。

## 3 言語 PoC の実測結果

各言語の本家最適化コンパイラ実行、`mimoid` Wasm 実行、および `mimoid` ARM64（`--emit obj` + `clang -O2`）実行の結果を次の表にまとめる。

### 機能・コンパイル統計と正当性

| 指標 | OCaml 5 (`bench_run` + `abort_effect`) | F# 8 (`BenchLib` + `MaybeBuilder`) | Koka 3.2.9 (`bench.kk` + `abort-cross`) |
| --- | --- | --- | --- |
| 入力 JSON / 出力サイズ (`.wasm` / `.o` / link) | `6.4K` / `9.7K` / `17K` / `52K` | `9.6K` / `12K` / `21K` / `69K` | `7.4K` / `11K` / `20K` / `69K` |
| 本家ネイティブ比較対象サイズ | `1.1M` (`ocamlopt -O2`) | .NET 8.0 SDK + マネージド実行 | `1.7M` (`koka -O2`) |
| `tail_resumptive_handlers` | `1` (`state_effect`) | `0` (`Option` + `Bind` 表現) | `2` (`state-effect` ネスト 2 段) |
| `general_cont_handlers` | `2` (`non_tail_effect`, `abort_direct`) | `0` | `2` (`non-tail-effect`, `abort-cross`) |
| `reuse_allocs` / `inlined_calls` | `3` / `1` | `3` / `5` | `4` / `3` |
| `cps_functions_converted` / `trampolines` | `4` / `12` | `4` / `14` | `4` / `13` |
| ADT・末尾/非末尾・相互再帰（Wasm & ARM64） | 全一致 (`2048`, `5000050000`, `1250025000`, `1`) | 全一致 (`2048`, `5000050000`, `1250025000`, `1`) | 全一致 (`2048`, `5000050000`, `1250025000`, `1`) |
| 効果 / コンピュテーション式（Wasm & ARM64） | `40`, `125`, `999`, `abort_effect(1/0)=999/7` | `compExpr(100,2,5)=60`, `(100,0,5)=-1` | `40`, `125`, `abort_cross(1/0)=999/7` |

前回の OCaml 5 PoC で失敗していた `abort_effect flag`（`If` の `then` 枝内にある `Abortive` `Perform`）は、`bench.mcore.json` そのままの再コンパイルで Wasm（`999n` / `7n`）と ARM64 `--emit obj`（`999` / `7`）の双方で期待値を返した。
また、前回 `--emit obj` 上で `exit 139` となっていた OCaml 5 の `sum_non_tail(50000)` と `tree_bench(10)` も、ARM64 `--emit obj` + `clang -O2` 上で完全に動作した。

### 実行時間の比較

10万回の効果・モナド反復ベンチマーク、および非末尾二分木再帰 `tree_bench(10)` を 1000 回繰り返すループベンチマークの実測値は次のとおりである。

| 言語 / ワークロード | 本家ネイティブ (`-O2` / Release) | `mimoid` Wasm (Node.js) | `mimoid` ARM64 (`--emit obj` + `clang -O2`) |
| --- | --- | --- | --- |
| OCaml 5: 効果 10万回 (`state + non_tail + abort_direct`) | `24.855 ms` (`ocamlopt -O2`) | `6.127 ms` | **`0.253 ms`** (~98.2x 高速) |
| Koka 3.2.9: 効果 10万回 (`state + non_tail + abort_cross`) | `168.266 ms` (`koka -O2`) | `18.960 ms` (~8.9x 高速) | **`8.171 ms`** (~20.6x 高速) |
| F# 8: コンピュテーション式 10万回 (`compExpr(100,2,5)`) | **`7.093 ms`** (.NET 8.0 JIT) | `2815.649 ms` | `46.161 ms` |
| OCaml 5: 木再帰込み 1000回 (`tree_bench + effects`) | **`9.18 ms`** (`ocamlopt -O2`) | `19866.65 ms` | `1711.92 ms` |
| F# 8: 木再帰込み 1000回 (`treeBench + compExpr`) | **`128.81 ms`** (.NET 8.0 JIT) | `60364.21 ms` | `2497.38 ms` |
| Koka 3.2.9: 木再帰込み 1000回 (`tree_bench + effects`) | **`49.899 ms`** (`koka -O2`) | `59155.26 ms` | `3067.18 ms` |

## 各言語から得られた知見と今後の課題

### 1. Algebraic Effects の静的降下が効く領域（Koka と OCaml 5）

Koka の `--dump-mcore` 出力を確認すると、2 段にネストした `state_effect`（`ask` と `yield_val`）および `non_tail_effect` はクロージャ確保ゼロの純粋算術演算へ展開されていた。
さらに、`abort_cross(flag)` のように `If` 分岐と別関数 `abort_helper` を越える効果も、`can_perform` による `__EffYield` / `__EffDone` バウンス表現への降下とインライン化によって Koka 本家の汎用証拠渡し実行（`168.266 ms`）に対して ARM64 で `8.171 ms`（約 20.6 倍高速）、Wasm で `18.960 ms`（約 8.9 倍高速）に達した。

### 2. F# コンピュテーション式における高階クロージャと小オブジェクト確保

F# のコンピュテーション式 `maybe { ... }` は言語機能としては `Bind` メソッドへクロージャ `fun x -> ...` を渡す糖衣構文であるため、`mimoid` へ渡した段階では `Closure` と `FSharpOption` の動的確保として現れる。
現行の `mimoid` は高階渡しされたクロージャの完全脱クロージャ化（Defunctionalization）や `Option` の非ボックス化（Scalar Replacement / Unboxing）を行わないため、`.NET 8.0` の世代別 GC + JIT（`7.093 ms`）に対して ARM64 で `46.161 ms`、Wasm で `2815.649 ms` となった。
また、F# の `Expr.TryGetReflectedDefinition` は外部パッケージなしで `Quotations` から型付き木を取得でき非常に軽量である一方、任意式を書くには `[<ReflectedDefinition>]` 属性の付与が必要になるため、実プロジェクト全体を扱う本番フロントエンドには `FSharp.Compiler.Service`（Tast）経由が現実的である。

### 3. 非末尾二分木再帰における自動 CPS トランポリンと Perceus 負荷

OCaml 5、F#、Koka の 3 言語いずれにおいても、`tree_bench(10)` を 1000 回反復するベンチマークでは、`mimoid` の ARM64 実行が `1711.92–3067.18 ms`、Wasm 実行が `19866.65–60364.21 ms` となり、ネイティブスタック上で直接再帰する本家（`9.18–128.81 ms`）より遅かった。
これは、スタック溢れを完全に防ぐ自動 CPS トランポリン（[ADR 0004](../adr/0004-auto-trampoline-fallback.md)）が、`mk_tree` / `sum_tree` / `flip_tree` のような有界深さの二分木再帰に対しても各ノードで `__TrampEnv`・`Closure`・`TAG_TRAMP_MORE` の `calloc` / `free` を行うためである。
また、Koka 自身は `--showicore` で極めて素直な初期 Core を出力するものの、`var acc := 0` のような局所ミュータブル参照（`local-var`）や多態エフェクトの `@open` 強制を含んだ構文へ広げるには `local` 参照や多態ディスパッチの翻訳追加が必要になる。

## まとめ

[ADR 0011](../adr/0011-frontend-core-ir-boundary.md)、[ADR 0012](../adr/0012-general-handle-branches-and-dynamic-effects.md)、および [ADR 0013](../adr/0013-aarch64-obj-trampoline-perceus-crash-fix.md) の実装により、`mimoid` は OCaml 5、F# 8、Koka 3.2.9 の 3 言語すべてを同一の `mcore-ir v1` 入力契約から Wasm と依存ゼロの ARM64 ネイティブバイナリ（`52K–69K` 規模）へコンパイルし、完全一致の実行結果を出せることが実証された。
今後の高速化に向けては、二分木などの有界再帰に対する選択的 CPS 化（またはハイブリッドスタック／デプスカウンタ付きトランポリン）と、F# コンピュテーション式のような小規模短命ボックス／非エスケープクロージャの脱仮想化・非ボックス化が次の有力な設計テーマとなる。

なお、上記の 2 課題は [ADR 0014](../adr/0014-bounded-direct-recursion-with-trampoline-fallback.md) および [ADR 0015](../adr/0015-known-closure-and-constructor-unboxing.md) として採択・実装され、統合後の再計測結果と最適化統計は [ADR 0014 と ADR 0015 統合後の 3 言語 PoC 再計測結果](adr0014-0015-poc-benchmark-comparison.md) に記録した。
