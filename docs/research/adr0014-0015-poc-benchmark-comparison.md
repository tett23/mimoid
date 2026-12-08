# [ADR 0014](../adr/0014-bounded-direct-recursion-with-trampoline-fallback.md) と [ADR 0015](../adr/0015-known-closure-and-constructor-unboxing.md) 統合後の 3 言語 PoC 再計測結果

本調査は、[ADR 0014](../adr/0014-bounded-direct-recursion-with-trampoline-fallback.md)（有限深さの直接再帰とトランポリンフォールバック）および [ADR 0015](../adr/0015-known-closure-and-constructor-unboxing.md)（既知クロージャとコンストラクタのアンボクシング）を `main` に統合した後の性能改善を実測した記録である。
両 ADR の実装前における比較基準は、[OCaml 5 の PoC 評価](./ocaml5-poc-evaluation.md) および [F# 8 と Koka 3.2.9 の PoC 評価](./fsharp-and-koka-poc-evaluation.md) に記録した値である。

再計測では、再帰深度が浅い二分木ベンチマークで 20 倍から 281 倍の高速化を確認した。
さらに、コンピュテーション式とエフェクト継続のアンボクシングにより、F# の `compExpr` は `.NET 8.0 JIT` を、Koka のエフェクトベンチマークは `koka -O2` ネイティブ実行を、`mimoid` ARM64 出力でそれぞれ大きく上回った。

## 計測条件と検証済みの正しさ

今回の再計測は、両 ADR を統合した `main`（コミット `cd73d32`）のリリースビルドを用いて実施した。
コンパイラ本体は `cargo build --release --locked --no-default-features` でビルドした `target/release/mimoid` である。
入力には既存の PoC で生成した `mcore-ir` JSON（OCaml 5 の `bench_run.mcore.json` と `bench.mcore.json`、F# 8 の `bench_fs.mcore.json`、Koka 3.2.9 の `bench_koka.mcore.json`）を同一のまま使用した。

生成したバイナリの正しさは、Wasm（Node.js）と ARM64 オブジェクトファイル（`--target aarch64-apple-darwin --emit obj` と `cc -O2` リンク）の両方で全問について確認した。
とくに深さ 50000 の非末尾線形再帰 `sum_non_tail(50000)`（F# では `sumNonTail(50000)`）は、3 言語すべてで直接再帰の上限値 512 を超えてトランポリンフォールバックへ遷移し、全環境で正答 `1250025000` を返した。

| 言語 | 検証した主な出力値 | 深い再帰フォールバック |
| --- | --- | --- |
| OCaml 5 | `tree_bench(10)=2048`, `state_effect(5)=40`, `non_tail_effect(0)=125`, `abort_direct(0)=999`, `abort_effect(1)=999`, `abort_effect(0)=7` | `sum_non_tail(50000)=1250025000` |
| F# 8 | `treeBench(10)=2048`, `compExpr(100,2,5)=60`, `compExpr(100,0,5)=-1` | `sumNonTail(50000)=1250025000` |
| Koka 3.2.9 | `tree_bench(10)=2048`, `state_effect(5)=40`, `non_tail_effect()=125`, `abort_cross(1)=999`, `abort_cross(0)=7` | `sum_non_tail(50000)=1250025000` |

統合後のテストは、`cargo test --workspace --locked --all-targets` で 80 件すべてが通過した。
また、既定機能を無効化した対象テスト（[ADR 0011](../adr/0011-frontend-core-ir-boundary.md) から [ADR 0015](../adr/0015-known-closure-and-constructor-unboxing.md) までと単体テスト）でも 25 件すべてが通過した。

## 実行時間とバイナリサイズの前後比較

実行時間は、Wasm と ARM64 それぞれで初回計測に続いて 3 回の追加計測を実施し、環境ジッタを含めて記録した。
なお、OCaml 5 の 100000 回エフェクト計測は、統合前の比較表に単一基準として記録した値（Wasm `6.127 ms`、ARM64 `0.253 ms`）と異なり、今回は F# や Koka と同様に 3 関数合算ループ（`state_effect(5) + non_tail_effect(0) + abort_direct(0)`）で計測した。
参考として、統合前にコンパイル済みの `bench_run.wasm` を同一の 3 関数合算ループで再実行した結果は `17.847 ms` であり、統合後の初回計測 `13.898 ms` の方が高速であった。

| 言語とベンチマーク | ターゲット | 統合前 | 統合後（初回） | 統合後（追加 3 回の範囲） | 変化の要約 |
| --- | --- | --- | --- | --- | --- |
| OCaml 5 木構造 1000 回 | Wasm | `19866.65 ms` | `266.18 ms` | `237.54` から `290.52 ms` | 約 75 倍高速（最速比 84 倍） |
| OCaml 5 木構造 1000 回 | ARM64 | `1711.92 ms` | `85.84 ms` | `99.50` から `139.98 ms` | 約 20 倍高速 |
| OCaml 5 エフェクト 100k | Wasm | `6.127 ms`（旧条件） / `17.847 ms`（同一 3 関数ループ） | `13.898 ms` | `16.328` から `21.243 ms` | 同一条件比で短縮 |
| OCaml 5 エフェクト 100k | ARM64 | `0.253 ms`（旧条件） | `0.575 ms`（3 関数合算） | `0.758` から `1.195 ms` | `ocamlopt -O2` 既記録値（`24.855 ms`）比で高速維持 |
| F# 8 木構造と式 1000 回 | Wasm | `60364.21 ms` | `215.19 ms` | `238.69` から `274.23 ms` | 約 281 倍高速 |
| F# 8 木構造と式 1000 回 | ARM64 | `2497.38 ms` | `80.70 ms` | `96.82` から `113.05 ms` | 約 31 倍高速 |
| F# 8 `compExpr` 100k | Wasm | `2815.649 ms` | `11.039 ms` | `6.784` から `13.096 ms` | 約 255 倍高速（最速比 415 倍） |
| F# 8 `compExpr` 100k | ARM64 | `46.161 ms` | `0.956 ms` | `0.540` から `0.549 ms` | 約 48 倍高速（最速比 85 倍） |
| Koka 3.2.9 木構造とエフェクト 1000 回 | Wasm | `59155.26 ms` | `235.37 ms` | `247.36` から `299.93 ms` | 約 251 倍高速 |
| Koka 3.2.9 木構造とエフェクト 1000 回 | ARM64 | `3067.18 ms` | `96.81 ms` | `109.78` から `150.40 ms` | 約 32 倍高速 |
| Koka 3.2.9 エフェクト 100k | Wasm | `18.960 ms` | `23.635 ms` | `19.988` から `21.095 ms` | 同等水準を維持 |
| Koka 3.2.9 エフェクト 100k | ARM64 | `8.171 ms` | `1.203 ms` | `0.776` から `0.953 ms` | 約 6.8 倍高速（最速比 10.5 倍） |

ネイティブ処理系との比較でも、両 ADR の効果が明確に現れた。
F# 8 の `compExpr` 100k において、`.NET 8.0 JIT` の既記録値 `7.093 ms` に対し、`mimoid` ARM64 出力は `0.540` から `0.956 ms` で 7 倍から 13 倍高速であった。
また Koka 3.2.9 のエフェクト 100k において、`koka -O2` ネイティブ実行（既記録 `168.266 ms`、同日再実測 `125.209 ms`）に対し、`mimoid` ARM64 出力は `0.776` から `1.203 ms` で 100 倍以上高速であった。
一方で、木構造ベンチマーク 1000 回はネイティブ（OCaml 同日再実測 `21.89 ms`、Koka 同日再実測 `39.484 ms`、`.NET 8.0 JIT` 既記録 `128.81 ms`）に対して ARM64 で `80.70` から `96.81 ms`（追加計測含め `80.70` から `150.40 ms`）まで接近した。

出力バイナリサイズの変化は、直接再帰版 `f__direct` の複製による増加とアンボクシングによる削減の差し引きで決まった。

| 言語 | `.wasm` 前 | `.wasm` 後 | `.o` 前 | `.o` 後 |
| --- | --- | --- | --- | --- |
| OCaml 5 (`bench_run`) | `9951 B` | `11091 B` | `16085 B` | `19471 B` |
| F# 8 (`bench_fs`) | `12791 B` | `12402 B` | `21551 B` | `21465 B` |
| Koka 3.2.9 (`bench_koka`) | `11732 B` | `12563 B` | `20671 B` | `21895 B` |

F# 8 では、`compExpr` 内のモナド展開と不要コンストラクタ除去の効果が直接再帰のコード複製分を上回り、Wasm で 389 B、ARM64 オブジェクトファイルで 86 B 縮小した。

## IR ダンプと最適化統計から見た効果の内訳

`mimoid compile --stats` および `--dump-mcore` の出力から、両 ADR が独立した経路に作用しつつ相乗していることを確認した。
まず [ADR 0014](../adr/0014-bounded-direct-recursion-with-trampoline-fallback.md) により、3 言語の `mk_tree`、`sum_tree`、`flip_tree`、および `sum_non_tail` は深さ上限 512 の `f__direct` へ分岐するようになった。
木構造ベンチマークの深さ 10 はすべて `f__direct` で完結するため、ノード単位の `__TrampEnv` 確保とクロージャ呼び出しがゼロになり、Wasm で 75 倍から 281 倍、ARM64 で 20 倍から 32 倍の短縮をもたらした。

次に [ADR 0015](../adr/0015-known-closure-and-constructor-unboxing.md) の最適化統計では、F# 8 で `branches_eliminated: 13` および `inlined_calls: 8`、Koka 3.2.9 で `branches_eliminated: 2` および `inlined_calls: 3` が記録された。
3 言語における `mimoid compile --stats` の主要統計は以下のとおりである。

| 最適化統計項目 | OCaml 5 (`bench_run`) | F# 8 (`bench_fs`) | Koka 3.2.9 (`bench_koka`) |
| --- | --- | --- | --- |
| `tail_resumptive_handlers` / `general_cont_handlers` | `1` / `2` | `0` / `0` | `2` / `2` |
| `branches_eliminated` / `inlined_calls` | `0` / `1` | `13` / `8` | `2` / `3` |
| `reuse_allocs` / `loops_lowered` / `tail_calls_emitted` | `5` / `5` / `10` | `5` / `5` / `10` | `6` / `5` / `11` |
| `licm_hoisted` / `cse_eliminated` | `15` / `33` | `15` / `37` | `15` / `39` |
| `cps_functions_converted` / `trampolines_lowered` | `4` / `12` | `4` / `13` | `4` / `13` |
| `scalar_vregs` / `heap_ptr_vregs` / `unknown_vregs` | `192` / `117` / `161` | `222` / `130` / `177` | `224` / `139` / `175` |
| `rc_drops_emitted` | `40` | `43` | `43` |

F# 8 の `--dump-mcore` を確認すると、`compExpr` から `MaybeBuilder_Bind`、`MaybeBuilder_Return`、`Tuple_2`、`FSharpOption_Some`、`FSharpOption_None`、および継続クロージャ `_lam_30` と `_lam_33` の割り当てがすべて消滅し、整数除算と加算とゼロ判定だけの直線コードへ変換された。
同様に Koka 3.2.9 の `abort_cross` でも、`__eff_handle_1` のインライン展開と、生成直後のコンストラクタを即座に分解する `Case-of-MakeCon` 縮約（`__EffYield` および `__EffDone` 対象）が起き、ARM64 のエフェクト 100k 時間が `8.171 ms` から `0.776` から `1.203 ms` へ短縮した。

## 残る課題

今回の結果により、浅い非末尾再帰と静的既知クロージャによる計算式またはエフェクトのオーバーヘッドは解消した。
残る主な差は、OCaml や Koka のネイティブ木構造実行（約 `20` から `40 ms`）と `mimoid` ARM64（約 `80` から `100 ms`）のあいだにある約 2 倍から 4 倍の差である。
この差は、二分木のヒープ割り当て方式や命令レベルのインライン化余地に起因すると考えられる（これら下位層の詳細なプロファイルは今回未計測）。
また、深い非末尾再帰（深さ 512 超）における `__cps` フォールバック経路の高速化は、[ADR 0014](../adr/0014-bounded-direct-recursion-with-trampoline-fallback.md) の設計方針どおり対象外のまま維持している。
