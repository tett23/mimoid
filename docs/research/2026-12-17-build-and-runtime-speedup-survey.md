# ビルドおよび実行高速化の調査（コード、IR、および実測プロファイル）

## 概要

本調査は、最新の `main`（コミット `b7bca97`）を対象に、コンパイラ自身の Rust ビルド時間、コンパイル実行時間（ビルド速度）、生成された `mCore` と `mSSA` の IR、および Wasm とネイティブ（AArch64）生成コードの実行速度を実測し、高速化候補を特定した記録である。

計測の結果、ボトルネックは次の 3 層に明確に集中していた。
1. **Rust クレート自身のビルドとテスト速度**：`mimoid` 本体（`src/` 配下計 `63,491` 行）が単一クレートに集約されているため、型チェック（`cargo check`）だけで `1` 分 `08` 秒、リリースビルド（`cargo build --release --locked --bin mimoid`）に `4` 分 `52` 秒を要する。また `languages/haskell` は `libpeghs 5c9e704`（`--nonmoving-gc`）導入後、デフォルト並列スレッド実行時に 5 分以上完了しない一方、`--test-threads=1` では `240.52` 秒で 81 件が通過する。
2. **`mimoid` コンパイラのコンパイル速度**：`workloads.json` 300 倍規模（`total_us = 3,497,209` us、`3.50` 秒）を `--profile-json` と `/usr/bin/sample` で計測したところ、未計測の最適化パス（`compute_escaped_vregs`、`analyze_uniqueness_and_branchless_reuse`、`analyze_local_allocs` 等）が約 `31.3%`（`1,093` ms）、`backend_codegen_us` が `22.6%`（`790` ms）、`lower_frontend_core_us` が `10.7%`（`375` ms）、`frontend_decode_us` が `10.0%`（`350` ms）、`cse_ssa_us` が `9.5%`（`333` ms）を占めた。サンプリングでは `String` や整数キー `BTreeMap` の比較と解放（`_platform_memcmp`、`free`、`_xzm_free_tc`）、および命令ごとの `inst_inputs` の `Vec` 確保が支配的であった。
3. **生成コードの実行速度と IR**：`scripts/run-benchmarks.sh` の実測では、ネイティブ `non_tail`（`42.7186` ms）で毎段発生する Darwin の `_calloc` と `_free`（計 `99,874` 回）、ネイティブ `list_fbip`（`9.4520` ms）の `_rev_inc` 逆アセンブリで確認された要素ごとの `BoxInt` / `UnboxInt` 分岐、および `ADR 0098` の `vectorize_loops_ssa` が配列や `Bytes` の `ArrayGet`/`ArraySet` ループのみを対象とし純粋数値ループ（`sum_loop` 等）を発火させない点が主要因である。

未確認事項として、クレート分割後の正確な `cargo build` 短縮時間、および各候補を実装した後の A/B 比較ベンチマークは今後の実装および検証段階に委ねる。

## 測定経路

```mermaid
flowchart TD
  Src["mimoid 最新 main (b7bca97)"] --> RustBuild["cargo check --timings / cargo build --release"]
  Src --> Bench["scripts/run-benchmarks.sh (workloads.json / cyclic_ones.json)"]
  Src --> Scale["wl_100x.json / wl_300x.json"]
  Scale --> Prof["--profile-json + /usr/bin/sample"]
  Bench --> WasmRun["Node.js (benchmarks/driver.js)"]
  Bench --> NativeRun["AArch64 cc -O2 (benchmarks/driver.c) + otool -tvV"]
  Prof --> Report["ボトルネック特定と候補整理"]
  WasmRun --> Report
  NativeRun --> Report
```

## 環境と方法

- **基準コミット**: `b7bca979`（`main`、[ADR 0095](../adr/0095-multithreaded-concurrent-runtime.md)〜0099 統合済み）
- **ホスト環境**: macOS (`aarch64-apple-darwin`、Apple Silicon ARM64)
- **ツール**: Rust `1.100.1`、`cc -O2`、Node.js、`otool -tvV`、`/usr/bin/sample`
- **入力と反復**:
  - Rust ビルド時間：`CARGO_INCREMENTAL=0 cargo check --locked --timings`（`--target-dir /tmp/mimoid_timings`）、および `cargo build --release --locked --bin mimoid`
  - 実行性能：`sh scripts/run-benchmarks.sh`（各ベンチマーク `5` 回反復平均、`sum_loop` `5,000,000` 回、`non_tail` `50,000` 段、`list_fbip` `200` 反復 × `1,000` 要素、`tree_fbip` `50` 反復 × `2,047` ノード）
  - コンパイル時間とサンプリング：`workloads.json` を名前衝突しないように `100` 倍（`/tmp/wl_100x.json`）および `300` 倍（`/tmp/wl_300x.json`）に複製して `--profile-json` を採取し、`300` 倍コンパイル中に `sample <pid> 2` を実行

## 結果

### 1. Rust クレートビルドとテスト時間

| 対象 | 計測条件 | 所要時間または規模 | 根拠と観測 |
| --- | --- | ---: | --- |
| `mimoid` ソース総行数 | `wc -l src/**/*.rs` | `63,491` 行 | `src/mcore.rs` `12,044` 行、`src/mssa.rs` `8,319` 行、`src/wasm.rs` `8,121` 行、`src/native/aarch64.rs` `6,297` 行、`src/native/x86_64.rs` `6,142` 行 |
| `cargo check` | `--locked`、新規 `target-dir` | `1` 分 `08` 秒 | 単一クレートのためフロントエンドからバックエンドまで直列検査 |
| `cargo build --release` | `--locked --bin mimoid` | `4` 分 `52` 秒 | 単一クレートへのコード集中による LLVM 最適化集中 |
| `languages/haskell` テスト | `libpeghs 5c9e704` (`--nonmoving-gc`) | `240.52` 秒（`--test-threads=1`） | デフォルト並列スレッド数では 5 分以上完了せず停滞 |

### 2. `mimoid` コンパイル時間（`wl_100x` と `wl_300x` の `--profile-json`）

| パス（`PassTimingUs`） | `wl_100x` Wasm（us） | `wl_100x` ARM（us） | `wl_300x` ARM（us） | `wl_300x` 割合 |
| --- | ---: | ---: | ---: | ---: |
| `backend_codegen_us` | `30,208` | `38,310` | `790,169` | `22.6%` |
| `lower_frontend_core_us` | `19,212` | `19,113` | `374,859` | `10.7%` |
| `frontend_decode_us` | `16,005` | `18,855` | `350,336` | `10.0%` |
| `cse_ssa_us` | `99,076` | `106,525` | `333,434` | `9.5%` |
| `infer_vreg_types_us` | `26,418` | `20,102` | `186,288` | `5.3%` |
| `rewrite_non_tail_recursion_us` | `4,608` | `18,495` | `159,056` | `4.5%` |
| `simplify_core_us` | `46,766` | `11,326` | `82,753` | `2.4%` |
| `lower_trampolines_us` | `7,144` | `103,356` | `43,349` | `1.2%` |
| `ssa_lower_func_us` | `59,605` | `21,819` | `34,819` | `1.0%` |
| `licm_ssa_us` | `973` | `1,107` | `30,856` | `0.9%` |
| 未計測差分（`analyze_local_allocs` 等） | 約 `224,824` | 約 `204,183` | 約 `1,093,000` | `31.3%` |
| `total_us` | `534,839` | `563,191` | `3,497,209` | `100.0%` |

`/usr/bin/sample` のトップオブスタックでは、`_platform_memcmp`（`145` サンプル）、`free`（`134`）、`_xzm_free_tc`（`94`）、`BTreeMap<u32/String, SetVal>` 破棄（`79` + `75`）、`_xzm_malloc_tc`（`75`）、`mssa::compute_escaped_vregs`（`73`）、`mssa::analyze_uniqueness_and_branchless_reuse`（`73`）、`mssa::infer_vreg_types`（`70`）、および `mssa::inst_inputs`（`37`）が上位を占めた。

### 3. 生成バイナリと実行速度・IR 調査（`workloads.json`）

| ワークロード | Wasm 時間（ms） | Wasm メモリ増分（B） | ARM64 時間（ms） | ARM64 確保/ヒット/解放 | 主なボトルネック根拠 |
| --- | ---: | ---: | ---: | --- | --- |
| `sum_loop`（500 万回） | `52.4026` | `0` | `4.0302` | `0 / 0 / 0` | ARM ループ本体は 5 命令（`cbnz`/`sub`/`add`/`mov`/`b`）だが、Wasm スカラー計算は `vectorize_loops_ssa` 対象外 |
| `licm_loop`（500 万回） | `24.6625` | `0` | `4.2240` | `0 / 0 / 0` | `licm_hoisted = 45` で定数展開済み |
| `tree_fbip`（50 × 2047） | `44.6207` | `393,216` | `0.4062` | `2,047 / 0 / 0` | Wasm 側の実行時間が ARM64 の `109.8` 倍 |
| `non_tail`（5 万段） | `1.3009` | `2,031,616` | `42.7186` | `99,874 / 49,936 / 99,874` | ARM64 `Obj`（Darwin `!as_exe`）が毎回 `_calloc` / `_free` を呼び Wasm（フリーリスト済み）の `32.8` 倍遅い |
| `lazy_unused` | `0.0022` | `0` | `0.0000` | `0 / 0 / 0` | サンク正格化で定数化 |
| `list_fbip`（200 × 1000） | `37.5340` | `0` | `9.4520` | `1,201 / 0 / 0` | `otool -tvV` 上の `_rev_inc`（`0x100002830`–`2888`）で要素ごとに `BoxInt` / `UnboxInt` 分岐とタグ変換を実行 |
| `cyclic_ones`（1 万段） | `0.1755` | `0` | `0.0138` | `1 / 0 / 0` | 最小構成 |

## 特定した高速化候補

### ビルド・コンパイル速度の候補
- **候補 B1（Rust ワークスペース分割）**：`src/`（`63,491` 行）を `mimoid-ir`（`frontend_ir`, `mcore`, `mssa`）、`mimoid-wasm`、`mimoid-native`、`mimoid-linker` のように複数クレートへ分割し、増分変更時の `cargo check` / `cargo build` を並列化する（`Cargo.toml` の `[dependencies]` 外部クレート依存ゼロは維持）。
- **候補 B2（`mssa.rs` のヒープ確保・`String` キー除去）**：
  - [src/mssa.rs](file:///Users/tett23/repositories/src/github.com/tett23/mimoid/src/mssa.rs#L2813) の `inst_inputs` が命令ごとに `Vec<VReg>` をヒープ確保するのを、コールバックまたは固定長バッファ `[VReg; 4]`（またはスライス参照）へ置き換える。
  - [src/mssa.rs](file:///Users/tett23/repositories/src/github.com/tett23/mimoid/src/mssa.rs#L7230-L7460) の `compute_escaped_vregs` と `analyze_local_allocs`、`analyze_uniqueness_and_branchless_reuse`（`sample` 合計 160 サンプル以上 + `BTreeMap` 群）で `String` キーと `BTreeSet<VReg>` の反復生成を `SymId` 配列と再利用可能な `BitSet` (`Vec<u64>`) へ置き換える。
  - [src/lib.rs](file:///Users/tett23/repositories/src/github.com/tett23/mimoid/src/lib.rs#L832-L894) の未計測パス（`analyze_local_allocs`, `compact_cfg`, `insert_shared_dups`, `analyze_uniqueness`, `vectorize_loops_ssa`）を `PassTimingUs` に接続し、ボトルネックを可視化する。
- **候補 B3（`languages/haskell` テスト並列化対策）**：`libpeghs 5c9e704`（`--nonmoving-gc`）でのスレッド競合停滞を回避するため、CI やスクリプトで `--test-threads=1`（または `--test-threads=2`）を指定するか、`peghs_parse` 呼び出し側の並列上限を制御する。

### 実行速度の候補
- **候補 R1（Darwin `!as_exe` のフリーリスト導入）**：`ADR 0099` で Linux `!as_exe` に導入した 8 ビンフリーリスト（あるいはスレッドローカルフリーリスト）を、`aarch64-apple-darwin` の `!as_exe`（`Obj` / `StaticLib`）にも適用し、`non_tail` の `_calloc` / `_free`（`42.7` ms）を Wasm 水準（`1.3` ms 級）へ近づける。
- **候補 R2（`list_fbip` / 均一表現の `SmallInt` 不変条件伝播と無分岐タグ付け）**：`_rev_inc`（[benchmarks/workloads.json](file:///Users/tett23/repositories/src/github.com/tett23/mimoid/benchmarks/workloads.json)）で `ICons` フィールドが `ValType::Unknown` になり `UnboxInt` + `BoxInt`（`lsl` + `asr` + `cmp` + `b.ne __mimoid_alloc`）が毎回走っている箇所について、閉じた単型データ型コンストラクタ（`IList` の `Int` フィールド等）では `SmallInt` / `Scalar` 表現を伝播して `BoxInt` / `UnboxInt` を省略する。
- **候補 R3（自動 SIMD の適用範囲拡大）**：[src/mssa.rs](file:///Users/tett23/repositories/src/github.com/tett23/mimoid/src/mssa.rs#L7708) の `vectorize_loops_ssa` を純粋配列アクセスだけでなくスカラー誘導変数や畳み込み（あるいは 4x/8x ループアンローリング）へ拡張する。

## 参考文献

- [P1] `tett23/mimoid`（`b7bca979`）、[src/lib.rs](file:///Users/tett23/repositories/src/github.com/tett23/mimoid/src/lib.rs#L820-L920)、[src/mssa.rs](file:///Users/tett23/repositories/src/github.com/tett23/mimoid/src/mssa.rs#L2813-L2845)、[src/mssa.rs](file:///Users/tett23/repositories/src/github.com/tett23/mimoid/src/mssa.rs#L5911-L5936)、[src/mssa.rs](file:///Users/tett23/repositories/src/github.com/tett23/mimoid/src/mssa.rs#L7230-L7460)、[src/mssa.rs](file:///Users/tett23/repositories/src/github.com/tett23/mimoid/src/mssa.rs#L7708-L7720)、参照日: 2026-12-17。
- [P2] 実測ログ（同コミット）、`sh scripts/run-benchmarks.sh`、`/tmp/wl_100x.json`・`/tmp/wl_300x.json` の `--profile-json`、`/usr/bin/sample`（`/tmp/mimoid_300x_sample.txt`）、`otool -tvV /tmp/wl_native`、`CARGO_INCREMENTAL=0 cargo check --locked --timings`、参照日: 2026-12-17。
