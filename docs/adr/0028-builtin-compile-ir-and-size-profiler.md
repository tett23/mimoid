# ADR 0028: 組み込みコンパイルパイプライン、IR 構造、およびバイナリサイズ プロファイラ

Status: proposed

## 文脈

`mimoid` は既存の `--stats` により最適化パスの発火回数と `ValType` 内訳を出力でき、さらにネイティブ `.text` に対しては `measure_aarch64_text_metrics` を備えている。
しかし、標準出力やライブラリ戻り値として、パスごとの経過時間、関数カテゴリ別の IR 命令密度、および Wasm セクション別またはネイティブシンボル別のバイトサイズ内訳を返す組み込みプロファイラは存在しない。

そのため、最近の計測調査（[ir-optimization-size-and-compile-speed-baseline.md](../research/ir-optimization-size-and-compile-speed-baseline.md)）では、外部に Rust 計測プログラムとバイナリ解析スクリプトを別途用意する必要が生じた。
そこで本 ADR では、外部クレート依存ゼロおよび `--no-default-features` 互換を維持したまま、`mimoid` 本体へ決定論的でオーバーヘッドの小さい組み込みプロファイラを導入する設計を定める。

## 調査した事項

現行コードベース（`main` `d3ac8e3`）の計測境界と依存関係を調査し、以下の 4 点を一次事実として確認した。

1. **コンパイルオプションと出力契約（[src/lib.rs](../../src/lib.rs#L195-L233)、[src/lib.rs](../../src/lib.rs#L468-L477)、[src/lib.rs](../../src/lib.rs#L720-L774)）**: `CompileOptions` は `emit_ir_dumps` 等を保持し、`CompileOutput` は `artifact`、`wasm`、`mcore_ir`、`mssa_ir`、`stats`、および `abi` を返す。現状 `compile_core_program` には時刻計測およびセクション別や命令別の集計経路が無い。
2. **最適化パスの呼び出し構造（[src/mcore.rs](../../src/mcore.rs#L326-L343)、[src/mcore.rs](../../src/mcore.rs#L813-L885)、[src/mssa.rs](../../src/mssa.rs#L271-L347)）**: `mcore::optimize_core_program` 内部には `specialize_typeclasses`、`lower_algebraic_effects`、サンク変換、`simplify_core`、依存型消去、`prune_unreachable_funcs`、および `rewrite_non_tail_recursion` が並び、`mssa::lower_to_ssa` 内部には `lower_func`、`if_convert_diamonds`、`licm_ssa`、`cse_ssa`、および `infer_vreg_types` が並ぶが、内部ラップタイムを外部へ返す仕組みは無い。
3. **CLI フラグと時間 API の互換性（[src/main.rs](../../src/main.rs#L18)、[src/main.rs](../../src/main.rs#L266-L350)、[src/main.rs](../../src/main.rs#L684-L693)）**: CLI は `--dump-mcore`、`--dump-mssa`、および `--stats` を stderr へ出力する構成になっており、`std::time::Instant` はまだ使われていない。また `wasm32-unknown-unknown` をホストとしてビルドし得るライブラリ層では、`Instant::now()` を直接呼ぶと実行時にパニックする環境がある。
4. **既存サイズ計測の不在（[src/native/mod.rs](../../src/native/mod.rs#L536-L557)、[src/wasm.rs](../../src/wasm.rs#L955-L963)）**: ネイティブ側には `.text` の命令種別を数える `measure_aarch64_text_metrics` がある一方、Wasm のセクション別バイト数、`Code` 関数別サイズ、およびシンボルカテゴリ別のサイズは本体内で集計されていない。

## 実装すること

### 1. プロファイル構造体とオプトインオプションの追加（[src/lib.rs](../../src/lib.rs)）

- `CompileOptions` に `pub enable_profiling: bool`（既定値 `false`、`for_embedding()` でも `false`）を追加する。
- `CompileOutput` に `pub profile: Option<CompileProfile>` を追加し、`enable_profiling == false` のときは計測タイマーおよび集計を一切動かさず `None` を返す。
- `CompileProfile` には以下の 3 群の構造化データを収め、テキスト整形メソッド `format_report(&self) -> String` と依存ゼロの手書き JSON 整形メソッド `to_json_string(&self) -> String` を提供する。
  - `timings_us: PassTimingUs`: フロントエンドデコード、`lower_frontend_core`、`mcore` 各サブパス（型クラス単相化、効果降下、サンク変換、簡約化、依存型消去、到達不能削除、非末尾再帰 CPS 変換）、`mssa` 各サブパス（SSA 変換、分岐融合、LICM、CSE、型推論、`lower_trampolines`）、IR ダンプ整形、`AbiManifest` 生成、およびバックエンドコード生成の経過マイクロ秒（`u64`）。
  - `ir: IrProfileSummary`: `core_funcs`、`ssa_funcs`、`ssa_blocks`、`ssa_insts`、`ssa_terms`、関数名規則によるカテゴリ別（末尾 `__direct` を直接再帰、末尾 `__cps` または名前内に `__tramp_` を含むものを CPS トランポリン、それ以外を通常関数とする 3 分類）の関数数と命令数、および主要 `SsaInst` と `SsaTerm` 種別カウント。
  - `artifact: ArtifactSizeBreakdown`: 合計バイト数、Wasm 出力時のセクション名別バイト一覧、`Code` 関数数および大型関数上位 `10` 件のサイズ、カスタムセクション `mimoid.abi.v1` バイト数、`abi_exports` と `abi_ctors` の件数、ならびにネイティブ AArch64 出力時の `NativeCodeMetrics` と `.text` シンボルカテゴリ別（`runtime_or_entry`、`adapter`、`direct_rec`、`cps_tramp`、および `user` の 5 分類）のシンボル数およびバイト数。

### 2. 非パニック時間計測ヘルパとパス計測の組み込み（[src/lib.rs](../../src/lib.rs)、[src/mcore.rs](../../src/mcore.rs)、[src/mssa.rs](../../src/mssa.rs)）

- 経過時間の計測には `#[cfg(not(all(target_arch = "wasm32", not(target_os = "wasi"))))]` ガード付きの `std::time::Instant` ラッパを使用し、`wasm32-unknown-unknown` 上で呼ばれた場合もパニックせず `0` マイクロ秒を返す。
- `optimize_core_program` と `lower_to_ssa` の既存公開シグネチャを壊さないよう、`Option<&mut PassTimingUs>` を受け取る内部または `*_profiled` 入口を用意し、`enable_profiling == true` の場合のみ各サブパスの開始と終了を記録する。

### 3. Wasm とネイティブのサイズ内訳収集（[src/wasm.rs](../../src/wasm.rs)、[src/native/mod.rs](../../src/native/mod.rs)）

- 生成済み Wasm バイト列を軽量走査してセクションごとのバイト数、`Code` 本体数、および上位大型関数サイズを集計する純 Rust ヘルパを追加する（外部クレート不使用）。
- ネイティブ出力では、`SsaProgram` と `EmitKind::Obj` の結果（AArch64 `.text` の場合は `measure_aarch64_text_metrics` を含む）および生成シンボル表のカテゴリ分類からサイズと命令内訳を収集する。

### 4. CLI オプション `--profile` と `--profile-json`（[src/main.rs](../../src/main.rs)）

- `mimoid compile` に `--profile`（人間向け要約表を stderr 出力）と `--profile-json`（1 行の機械可読 JSON を stderr 出力）を追加する。
- 両フラグが指定されていない通常の `mimoid compile` では `enable_profiling = false` を保ち、既存の出力と終了コードと性能に影響を与えない。
- `--profile` または `--profile-json` 単独指定時も、`--dump-mcore` と `--dump-mssa` が無ければ `emit_ir_dumps = false`（[ADR 0027](0027-runtime-dispatch-codegen-and-compiler-fastpaths.md)）を維持する。

## 実装しないこと

- 生成された実行バイナリ側へ呼び出し回数やタイマーコードを挿入する実行時プロファイル計装（将来の独立した ADR へ分離する）。
- [Cargo.toml](../../Cargo.toml) への外部クレート追加。
- `--profile` 指定時以外での常時時間計測または既定 `CompileOptions::default()` の挙動変更。

## 不変条件

- I1: `enable_profiling == false`（および CLI で `--profile` と `--profile-json` 未指定）のとき、`CompileOutput.profile` は `None` であり、`artifact`、`wasm`、`stats`、および終了コードは有効化時と完全に一致する。
- I2: `enable_profiling == true` のとき、`CompileOutput.profile` は `Some(...)` となり、`ir.ssa_funcs` は `ir` カテゴリ別 3 分類の関数数和と一致し、`ir.ssa_terms` は `ir.ssa_blocks`（基本ブロック 1 つにつき終端 1 命令としてブロック総数）と一致する。さらに `artifact.total_bytes == artifact.len()` かつ Wasm 出力では各セクションサイズ和 `+ 8 == wasm.len()` を満たす。
- I3: `--profile-json` の出力は単一行の妥当な JSON オブジェクトであり、`timings_us`、`ir`、`artifact` の 3 キーを含み、任意の基本モジュールおよび空機能構成（`--no-default-features`、`--no-opt`）でも欠落やパニックを起こさずに生成される。
- I4: `wasm32-unknown-unknown` を含む全ターゲットおよび `wasm32` ホスト互換ビルドで `std::time::Instant` 呼び出しによるコンパイルエラーや無条件パニックを起こさない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `CompileOptions::for_embedding()`（`enable_profiling == false`）でコンパイル | `profile.is_none()` かつ `--profile` 有効時と出力バイト列と `stats` が完全一致 | I1 |
| `workloads.json` を `enable_profiling = true` で Wasm と ARM64 `.o` へコンパイル | Wasm セクション合計 `+ 8 == wasm.len()`、`ir.ssa_funcs` と 3 分類和および `ir.ssa_terms` とブロック数和が一致し、`.text` カテゴリ和が総 `.text` サイズ以内 | I2 |
| `mimoid compile ... --profile-json` および `--profile --no-opt` | 単一行 JSON が `timings_us`、`ir`、および `artifact` を含み、最小 1 関数でも欠落なく生成 | I3 |
| `--no-default-features` ビルドおよび `wasm32-unknown-unknown` 向けプロファイラ呼び出し | コンパイルが通り、非 WASI wasm32 ホストでも時間計測がパニックせず完了 | I4 |

## 受けいれ条件

- A1: `cargo test --locked --all-targets`、`cargo test --locked --all-features --all-targets`、および `--no-default-features` の対象テストがすべてパスする。
- A2: 新設テスト `tests/builtin_profiler_adr0028.rs` が I1 から I4 と境界入力を自動検証する。
- A3: `./target/release/mimoid compile benchmarks/workloads.json -o /tmp/p.wasm --profile` と `--profile-json` を実機で実行し、各パス所要時間、IR 密度、およびサイズ内訳表が出力されることを手動確認する。

## テスト設計

- 統合テスト `tests/builtin_profiler_adr0028.rs` を先に失敗する形で書いてから実装する。テスト名は以下とする。
  - `adr0028_i1_profiling_disabled_returns_none_and_keeps_artifact_identical`
  - `adr0028_i2_wasm_sections_and_native_ir_counts_match_compiled_output`
  - `adr0028_i3_cli_profile_and_profile_json_emit_valid_reports_across_modes`
  - `adr0028_i4_profiler_builds_and_runs_safely_without_default_features`
- 手動確認（A3）: 実装後に `--profile` と `--profile-json` を `benchmarks/workloads.json` に対して実行し、出力された `Code` および `Custom(mimoid.abi.v1)` バイト数と全セクション合計の一致を確かめる。

## トレードオフ

- `enable_profiling == false` の既定分岐は実行時判定数回のみであり、プロファイル無効時のコンパイル速度へ影響しない。一方、セクション走査ヘルパをライブラリへ内蔵するため `mimoid` バイナリ自体は数 KB 増加するが、外部ツール不要で即座にボトルネックを計測できる利点が上回る。
- これに対し、実行時プロファイル計装（ゲストバイナリの関数呼び出し計数）を本 ADR へ含めないことで、計測対象の責務をコンパイラと静的成果物に限定できる。したがって、生成コードの正確性と性能を乱さずにプロファイラを段階導入できる。

## 参考文献

- [ir-optimization-size-and-compile-speed-baseline.md](../research/ir-optimization-size-and-compile-speed-baseline.md)
- [ADR 0006: 回帰ベンチマーク基盤と mSSA 値種別（ValType）の導入](0006-benchmark-harness-and-mssa-valtype.md)
- [ADR 0016: バイナリ形式 mcore-ir の採用、mcore-ir JSON の破棄、およびクレート直接入力 API の整備](0016-binary-mcore-ir-and-crate-api.md)
- [ADR 0027: 実行時ディスパッチ・分岐コード生成・Wasm アロケータ・CLI ダンプ抑止による高速化](0027-runtime-dispatch-codegen-and-compiler-fastpaths.md)
