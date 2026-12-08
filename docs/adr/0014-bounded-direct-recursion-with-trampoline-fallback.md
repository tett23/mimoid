# ADR 0014: 有界深さ直接再帰と自動 CPS トランポリンフォールバックの併用

Status: accepted-pending

## 文脈

[ADR 0004](0004-auto-trampoline-fallback.md) で導入した自動 CPS 変換とトランポリン変換により、`mimoid` は深い非末尾再帰でも Wasm とネイティブの双方でスタック溢れを起こさずに完走できるようになった。
しかし、[OCaml 5・F#・Koka の PoC 実装による接続方式と実行性能の実測評価](../research/fsharp-and-koka-poc-evaluation.md) で判明したとおり、`tree_bench(10)`（再帰深さ `10`）の 1,000 回実行は本家ネイティブ（`9.18–128.81 ms`）に対して `mimoid` ARM64 が `1711.92–3067.18 ms`、Wasm が `19866.65–60364.21 ms` と大幅に低速になった。

これは、二分木再帰など浅い深さで終わる非末尾再帰であっても、各再帰ステップで `__TrampEnv`、継続 `Closure`、および `TAG_TRAMP_MORE` を動的確保して `calloc`/`free` とクロージャ間接呼び出しを繰り返しているためである。
したがって、深い再帰に対するスタック安全性を損なわずに、浅い・中規模の非末尾再帰（有界深さ内）をゼロアロケーションの直接呼び出しで実行できるハイブリッド方式へ拡張する必要がある。

## 調査した事項

現行 `main`（`1d4e80a` 時点のコード本体）の [src/mcore.rs](../../src/mcore.rs) と既存テスト・ワークロードから次の事実を確認した。

- [src/mcore.rs](../../src/mcore.rs)（5608–5700 行）の `rewrite_non_tail_recursion` は、`find_non_tail_recursive_targets`（5720–5814 行）が特定した全非末尾再帰 SCC に対し、例外なく公開入口を `f__cps(..., Closure("__tramp_id", []))` の末尾呼出へ置き換えている。
- `find_non_tail_recursive_targets` 自体は自己末尾再帰（`sum_acc` 等）と相互末尾再帰（`is_even`/`is_odd` 等）を変換対象から除外しているため、それらの関数は CPS・トランポリン化されない。
- 一方、`mk_tree`、`sum_tree`、`flip_tree`、`sum_non_tail`、および `fib` は非末尾再帰を 1 箇所でも持つため、入力規模にかかわらず最初から 1 段目より `__cps` 経路を通る。
- [tests/trampoline_adr0004.rs](../../tests/trampoline_adr0004.rs)（471–507 行）の `adr0004_i1_non_tail_linear_tree_and_mutual_recursion_avoid_stack_overflow` は `tree_fib_json(20)` に対して `cps_functions_converted >= 1` と計算結果 `6765` を検査し、`non_tail_sum_json(100_000)` と `mutual_non_tail_json(50_000)` に対して `trampolines_lowered >= 1` とスタック溢れ回避を検査している。
- [tests/cyclic_and_perceus_adr0009.rs](../../tests/cyclic_and_perceus_adr0009.rs)（396–449 行）は [benchmarks/workloads.json](../../benchmarks/workloads.json) について `TAG_TRAMP_PACK`/`TAG_TRAMP_DONE`/`TAG_TRAMP_MORE` の出現を検査しており、[tests/regalloc_adr0007.rs](../../tests/regalloc_adr0007.rs)（929–955 行）は同ワークロードの AArch64 メモリ命令数上限（`<= 1160`）を検査している。

## 実装すること

非末尾再帰 SCC に対し、有界深さまでの直接スタック再帰と、深さ超過時の自動 CPS トランポリンへの切替を組み合わせるハイブリッド降下を導入する。

### 1. 深さ上限つき直接再帰ラッパー（`f__direct`）とフォールバック

- **定数深さ閾値（`DIRECT_DEPTH_LIMIT`）**: コールスタック溢れを確実に防ぐ上限値（例として `512` 段。`ValType::Scalar` の残余深さカウンタ `__depth_rem` として 1 引数を追加する）を定める。
- **ハイブリッド 2 経路の生成**:
  - `rewrite_non_tail_recursion` において、各対象関数 `f(p1, ..., pk)` に対して従来どおり完全スタック安全な `f__cps(p1, ..., pk, k)`（したがって `cps_functions_converted` は維持される）を生成する。
  - 同時に、同じ SCC の非末尾呼び出しをすべて直接呼び出し `g__direct(args..., depth_rem - 1)` として維持し、関数入口で `depth_rem <= 0` の場合のみ即座に `f__cps(p1, ..., pk, Closure("__tramp_id", []))`（末尾呼び出し）へ切り替える `f__direct(p1, ..., pk, depth_rem)` を生成する。
  - 元の公開関数 `f(p1, ..., pk)` の本体は `f__direct(p1, ..., pk, DIRECT_DEPTH_LIMIT)` の末尾呼び出しに置き換える。
- **相互再帰とターゲット固有 ABI の考慮**:
  - 相互再帰 SCC 内でも全メンバーが同じ `__depth_rem` 引数を引き回すため、`depth_rem <= 0` に達した呼び出し先メンバーの入口で `g__cps(..., __tramp_id)` へフォールバックする。
  - ネイティブ ABI レジスタ上限（AArch64 は 8 引数、x86_64 は 6 引数）との関係で引数追加により既存トランポリン発火条件が変わる関数や、`benchmarks/workloads.json` の AArch64 メモリ命令数予算（`<= 1160`）への影響は、`f__direct` 側の `reuse_allocs` とレジスタ利用最適化、または引数数に基づく対象判定と合わせて検証する。

### 2. Perceus 再利用と `--no-cps` / `--no-tail-call` 境界の維持

- `f__direct` 内では継続クロージャ分割が起きないため、既存の Perceus 所有権・`reuse_allocs` 解析（[ADR 0009](0009-cyclic-letthunk-and-perceus-drop.md)）が `flip_tree` 等の中間ノード構築・破棄へ直接適用される。
- `--no-tail-call`（`TailCallMode::PlainCall`）指定時も、`f__direct` の非末尾直接再帰自体は Wasm の `call` 命令で `DIRECT_DEPTH_LIMIT`（例 `512` 段）まで安全に実行でき、それ以上は `f__cps` の統一トランポリンへフォールバックする。

## 実装しないこと

- セグメント化スタック、WasmFX / Stack Switching 拡張、または OS スレッドごとのハードウェアガードページ検出の新設。
- 末尾再帰ループ最適化済み関数（`sum_acc` や `is_even`/`is_odd`）への深さカウンタ挿入。
- `benchmarks/workloads.json` における既存 [ADR 0007](0007-native-linear-scan-regalloc.md)（`<= 1160` メモリ命令）および [ADR 0009](0009-cyclic-letthunk-and-perceus-drop.md) の要件緩和。

## 不変条件

- I1: 再帰深さが `DIRECT_DEPTH_LIMIT` 以下である非末尾再帰プログラム（例：`mk_tree(10)`、`flip_tree`、`sum_tree`、`tree_bench(10)`、`fib(20)`、`sum_non_tail(100)`）を実行したとき、トランポリン用ヒープ箱（`TAG_TRAMP_MORE` / `TAG_TRAMP_PACK`）の動的確保および実行カウントが `0` であり、Wasm とネイティブの双方で正しい計算結果を返す。
- I2: 再帰深さが `DIRECT_DEPTH_LIMIT` を超える線形・相互・木構造の非末尾再帰（例：`sum_non_tail(50_000)`、`sum_non_tail(100_000)`、`mutual_non_tail(50_000)`）を実行したとき、`__depth_rem <= 0` で `f__cps` へ引き継がれてスタック溢れ（`RangeError` や SIGSEGV）を起こさず期待値を返す。
- I3: 自己末尾再帰（`sum_acc`）と相互末尾再帰（`is_even`/`is_odd`）には深さカウンタが追加されず、`cps_functions_converted == 0` のまま維持される。
- I4: [ADR 0004](0004-auto-trampoline-fallback.md)、[ADR 0007](0007-native-linear-scan-regalloc.md)（`mem_insns <= 1160`）、[ADR 0009](0009-cyclic-letthunk-and-perceus-drop.md)、[ADR 0012](0012-general-handle-branches-and-dynamic-effects.md)、および [ADR 0013](0013-aarch64-obj-trampoline-perceus-crash-fix.md) の全既存テストが回帰しない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 空またはベースケース（`sum_non_tail(0)`、`tree_bench(0)`） | 直接経路で即終了し `0` と `2` を返す（トランポリン実行 0 回） | I1 |
| 浅い二分木再帰（`tree_bench(10)`、`fib(20)`） | 直接スタック再帰のみで `2048` と `6765` を返し、トランポリン動的確保 0 回 | I1 |
| 閾値ちょうど（`sum_non_tail(DIRECT_DEPTH_LIMIT)`） | 直接経路または境界切替で正答を返し、スタック安全に終了する | I1, I2 |
| 閾値超過（`sum_non_tail(DIRECT_DEPTH_LIMIT + 1)`、`sum_non_tail(100_000)`、`mutual_non_tail(50_000)`） | `__cps` トランポリンへ自動移行してスタック溢れなく正答を返す | I2 |
| 末尾再帰（`sum_acc(100_000, 0)`） | ハイブリッド化や CPS 化の対象外のままループ化する | I3 |
| `benchmarks/workloads.json` 全ターゲット | `adr0007_i4`（`<= 1160` 命令）および `adr0009_i2` を満たす | I4 |

## 受けいれ条件

- A1: [src/mcore.rs](../../src/mcore.rs) に `f__direct` ハイブリッド生成を実装し、全 7 ターゲット（`--no-default-features` 含む）でコンパイルできる。
- A2: 新規テストファイル（`tests/bounded_direct_recursion_adr0014.rs` 予定）に `adr0014_i1_...` から `adr0014_i4_...` の自動テストを実装し、動的アロケータカウンタ等で `tree_bench(10)` 実行時のトランポリン確保ゼロと `sum_non_tail(100_000)` のトランポリン完走を実測検証する。
- A3: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace --locked --all-targets`、`cargo test --locked --no-default-features --lib --bins --tests`（または分離対象全テスト）、文書更新（[仕様書](../specifications.md)）、および `adr-guard` がすべて通過する。

## テスト設計

- **TDD 手順**: 実装前に `tests/bounded_direct_recursion_adr0014.rs` へ `adr0014_i1_...` から `adr0014_i4_...` を作成し、`--emit obj` のカスタム `calloc` カウンタ上で `tree_bench(10)` がトランポリン・クロージャ確保ゼロにならない（現状は `TRAMP_MORE`/`Closure` が数万回確保される）失敗を先に確かめる。
- **性能・確保数検証**: C ドライバで `tree_bench(10)`（深さ 10）と `sum_non_tail(DIRECT_DEPTH_LIMIT + 1)` と `sum_non_tail(100_000)` を `--emit obj` で実行し、`tree_bench(10)` の総 `calloc` 回数が木ノード構築（または再利用後さらに削減）のみであること、および `sum_non_tail(100_000)` が正常値 `5000050000` を返すことを検証する。
- **Wasm 実行検証**: Node.js で `tree_bench(10)`、`sum_non_tail(100_000)`、および `--no-tail-call` 下での相互非末尾再帰を検証する。

## トレードオフ

- **コードサイズ増 vs 実行速度**: 各非末尾再帰 SCC ごとに `__direct` と `__cps` の 2 バージョン（入口の共有判定付き）を持つため中間命令数が少し増える。
  一方で、通常の大多数の木構造・分割統治計算ではクロージャ確保と間接コールが完全に消えるため実行速度が大幅に向上し、`ADR 0007` の `workloads.json` 命令数上限への影響も実装時に検証する。
- **固定 `DIRECT_DEPTH_LIMIT`（例 `512`）の保守性**: 1 フレーム当たりのネイティブ／Wasm スタック消費は数ワード〜数十バイトであるため `512` 段は一般環境のスタック上限に対して十分に安全であり、それ以上の深さだけトランポリンへ逃がせる。

## 参考文献

- [OCaml 5・F#・Koka の PoC 実装による接続方式と実行性能の実測評価](../research/fsharp-and-koka-poc-evaluation.md)
- [ADR 0004: 自動トランポリンフォールバック](0004-auto-trampoline-fallback.md)
- [ADR 0007: ネイティブバックエンド向け線形走査レジスタ割当とスピル最適化](0007-native-linear-scan-regalloc.md)
- [ADR 0009: 循環 LetThunk 評価と Perceus 所有権・再利用・Drop 最適化](0009-cyclic-letthunk-and-perceus-drop.md)
