# ADR 0105: コンパイル速度改善、クレート分割、および Haskell テスト並列制御

Status: accepted

## 文脈

`mimoid` コンパイラは `src/` 配下のコード規模が肥大化し、単一クレートのままでは Rust の増分ビルド時間と CI 時間が長くなっている。`docs/research/2026-12-17-build-and-runtime-speedup-survey.md` の実測では、型チェック（`cargo check`）に `1` 分 `08` 秒、リリースビルドに `4` 分 `52` 秒を要した。

さらに、コンパイラ自身の実行時間でも仮想レジスタ解析のヒープ確保と文字列キー比較が大きな割合を占めている。`workloads.json` 300 倍規模の `--profile-json` 計測では `total_us = 3,497,209` us のうち未計測パス差分が約 `31.3%`（`1,093` ms）を占め、`/usr/bin/sample` でも `String` キー比較や `BTreeMap` 解放、命令ごとの `Vec` 確保が上位に並んだ。

加えて、言語フロントエンドのテストでは `languages/haskell` の並列実行が CI で停滞する問題が顕在化している。`libpeghs 5c9e704` 導入後、既定のスレッド数では 5 分以上完了しない一方、`--test-threads=1` では `240.52` 秒で 81 件が通過した。

本 ADR は、これら 3 層のうちビルド速度とコンパイル速度およびテスト安定性に関わる候補 B1、B2、B3 を一括で設計し、既存機能と外部依存ゼロの制約を保ったまま段階的に実装するための境界を定める。生成コード側の実行速度改善（候補 R1、R2、R3）は別 ADR に分離する。

## 調査した事項

最初にクレート構成と機能フラグを確認した。[Cargo.toml](../../Cargo.toml#L1-L14) では単一パッケージ `mimoid` が定義されており、`[features]` に `default = ["emet-frontend"]`、`emet-frontend = []`、`c-abi = []` が並び、`[dependencies]` は空で外部クレート依存を持たない。独立クレート群のうち [languages/haskell/Cargo.toml](../../languages/haskell/Cargo.toml#L1-L10) と [languages/common/Cargo.toml](../../languages/common/Cargo.toml#L1-L12) はそれぞれ独立した `[workspace]` として `mimoid = { path = "../.." }` に依存している。

次にモジュール公開構成とプロファイル計測の漏れを確認した。[src/lib.rs](../../src/lib.rs#L3-L22) は `builtins`、`c_abi`（`c-abi` feature）、`component`、`emet`（`emet-frontend` feature）、`frontend_ir`、`json`、`mcore`、`mssa`、`native`、`profiler`、`runtime`、`sym`、`wasm` を公開している。[src/profiler.rs](../../crates/mimoid-ir/src/profiler.rs#L54-L74) の `PassTimingUs` には 19 個の計測フィールドがあるが、[src/lib.rs](../../src/lib.rs#L832) の `mssa::compact_cfg`、[src/lib.rs](../../src/lib.rs#L893) の `mssa::analyze_local_allocs`、[src/mssa.rs](../../src/mssa.rs#L587) の `insert_shared_dups`、[src/mssa.rs](../../src/mssa.rs#L589) の `analyze_uniqueness_and_branchless_reuse`、[src/mssa.rs](../../src/mssa.rs#L628) の `vectorize_loops_ssa` は `measure_slot_us` で計測されていない。

続いて `src/mssa.rs` のホットパスを調べた。[src/mssa.rs](../../src/mssa.rs#L2813-L2886) の `inst_inputs` は命令ごとに `Vec<VReg>` を新しく確保して返し、同ファイル内の 11 箇所（1896、1932、3115、3832、4183、5151、7150、7209、7344、7955、7964 行目）から反復呼び出しされている。[src/mssa.rs](../../src/mssa.rs#L7220-L7300) の `analyze_uniqueness_and_branchless_reuse` はブロックごとに `Option<BTreeSet<VReg>>` を保持し、データフロー反復ごとに辺集合を複製と交差で更新している。[src/mssa.rs](../../src/mssa.rs#L7420-L7475) の `compute_escaped_vregs` と [src/mssa.rs](../../src/mssa.rs#L7621-L7680) の `analyze_local_allocs` は `BTreeMap<String, BTreeSet<usize>>` で非エスケープ引数集合を管理し、不動点ループのたびに `BTreeSet<VReg>` を再構築している。一方、[src/sym.rs](../../crates/mimoid-ir/src/sym.rs#L4-L5) の `SymId`、[src/sym.rs](../../crates/mimoid-ir/src/sym.rs#L42-L46) の `SymTable`、[src/sym.rs](../../crates/mimoid-ir/src/sym.rs#L402-L498) の `BitSet` はすでに外部依存なしで実装されている。

最後に CI ワークフローでの言語テスト実行を確認した。[.github/workflows/ci.yml](../../.github/workflows/ci.yml#L112-L131) ではすでに `--workspace` を付けて `clippy`、`test`、`check` を実行している。一方、[.github/workflows/ci.yml](../../.github/workflows/ci.yml#L219-L223) の `Build and test independent language crate` では `cargo +stable test --manifest-path "languages/${{ matrix.lang }}/Cargo.toml" --all-targets` をスレッド数無指定で実行している。

## 実装すること

第一に、候補 B1 としてルート `Cargo.toml` をワークスペース化し、`src/` を `crates/mimoid-ir`、`crates/mimoid-wasm`、`crates/mimoid-native`、およびルート統合クレート `mimoid` の 4 クレートへ分割する。すべてのメンバークレートの `[dependencies]` はワークスペース内 `path` 依存のみとし、外部クレート依存ゼロを維持する。

第二に、候補 B2 として `src/mssa.rs` のヒープ確保と文字列比較を除去する。`inst_inputs` をコールバック走査関数 `for_each_inst_input` へ置き換えて命令ごとの `Vec<VReg>` 確保をなくし、`compute_escaped_vregs`、`analyze_local_allocs`、`analyze_uniqueness_and_branchless_reuse` の `BTreeMap<String, BTreeSet<usize>>` と `BTreeSet<VReg>` を関数インデックス配列と再利用可能な `BitSet` へ移行する。

第三に、候補 B2 の一部として `PassTimingUs` に未計測パスの 5 フィールドを追加し、`src/lib.rs` と `src/mssa.rs` の各パス呼び出しを `measure_slot_us` で囲う。これにより `total_us` に占める未計測差分を可視化する。

第四に、候補 B3 として `.github/workflows/ci.yml` の `languages` ジョブで `matrix.lang == 'haskell'` の場合に `RUST_TEST_THREADS=1` を指定してテストを実行する。既存テストコードの構造や `libpeghs` 側の呼び出し規約は変更しない。

## 実装しないこと

実行時性能を改善する候補 R1（Darwin `!as_exe` のフリーリスト導入）、候補 R2（閉じた単型データ型の `SmallInt` 不変条件伝播）、候補 R3（自動 SIMD のスカラー誘導変数拡張）は本 ADR の対象に含めない。また、`languages/haskell` 内部でのプロセス内パーサ直列化や `libpeghs` 自体の GC オプション変更も行わない。

## 型とデータ構造

### ワークスペース分割構成（候補 B1）

ルート `Cargo.toml` を `[workspace]` 兼統合ファサードクレート `mimoid` とし、バックエンドと IR を 3 つの内部クレートへ分離する。`CompileOptions` や `TargetTriple` など複数のバックエンドが共有するオプション型は `mimoid-ir` に配置し、ルートクレート `mimoid` から `pub use` で再エクスポートすることで既存の公開 API と `languages/*` からの参照パスを維持する。

```toml
# ルート Cargo.toml
[workspace]
members = [
  "crates/mimoid-ir",
  "crates/mimoid-wasm",
  "crates/mimoid-native",
  ".",
]
resolver = "3"

[package]
name = "mimoid"
version = "0.1.0"
edition = "2024"

[features]
default = ["emet-frontend"]
emet-frontend = []
c-abi = []

[dependencies]
mimoid-ir = { path = "crates/mimoid-ir" }
mimoid-wasm = { path = "crates/mimoid-wasm" }
mimoid-native = { path = "crates/mimoid-native" }
```

各クレートの責務分担は次の表のとおりである。

| クレート | 収容するモジュール | 依存するクレート |
| --- | --- | --- |
| `mimoid-ir` | `builtins`、`sym`、`profiler`、`frontend_ir`、`mcore`、`mssa`、`runtime`、共有オプション型 | なし（外部依存ゼロ） |
| `mimoid-wasm` | `wasm`、`wasm_embed`、`component` | `mimoid-ir` |
| `mimoid-native` | `native`（`aarch64`、`x86_64`、`elf`、`macho`、`linker`） | `mimoid-ir` |
| `mimoid` | `lib.rs`（`compile_*` 統合API）、`json`、`emet`、`c_abi`、`main.rs` | `mimoid-ir`、`mimoid-wasm`、`mimoid-native` |

### `mssa` ゼロ確保走査と `BitSet` 拡張（候補 B2）

`inst_inputs` の代替としてコールバック型の走査関数を導入し、可変長引数を持つ `AllocCon`、`Call`、`AllocReuse`、`ApplyClosure` でも一時 `Vec` を作らずにスライスを直接走査する。また、`src/sym.rs` の `BitSet` に集合積と領域再利用のメソッドを追加する。

```rust
// crates/mimoid-ir/src/mssa.rs
pub(crate) fn for_each_inst_input<F: FnMut(VReg)>(inst: &SsaInst, mut f: F);

// crates/mimoid-ir/src/sym.rs (BitSet への追加メソッド)
impl BitSet {
    pub fn copy_from(&mut self, other: &Self);
    pub fn intersect_with(&mut self, other: &Self);
}

// compute_escaped_vregs の新シグネチャ
fn compute_escaped_vregs_into(
    func: &SsaFunc,
    func_index_by_name: &SymTable,
    non_escaping_params: &[BitSet],
    escaped_out: &mut BitSet,
);
```

### `PassTimingUs` 拡張（候補 B2）

`src/profiler.rs` の `PassTimingUs` に未計測の 5 パスを追加し、すべて既定値 `0`（`u64`）のマイクロ秒カウンタとして記録する。

```rust
pub struct PassTimingUs {
    // 既存 19 フィールドはそのまま維持する
    pub insert_shared_dups_us: u64,
    pub analyze_uniqueness_us: u64,
    pub vectorize_loops_ssa_us: u64,
    pub analyze_local_allocs_us: u64,
    pub compact_cfg_us: u64,
}
```

### CI の Haskell テスト並列制御（候補 B3）

`.github/workflows/ci.yml` の `languages` ジョブ内テストステップにおいて、`matrix.lang == 'haskell'` のときのみ `RUST_TEST_THREADS=1` を環境変数に与えて `cargo +stable test` を実行する。他の言語クレートは既定の並列実行を維持する。

## 不変条件

`I1`: ワークスペース分割後のルート `mimoid` クレートおよび全メンバークレートの `[dependencies]` には外部クレートが存在せず、`mimoid` は分割前と同一の公開シンボルおよび `emet-frontend` と `c-abi` の feature 構成を公開する。

`I2`: `for_each_inst_input` がコールバックへ渡す `VReg` の列は、任意の `SsaInst` に対して従来の `inst_inputs` が返す `Vec<VReg>` の要素および出現順序と一致する。

`I3`: `BitSet` と関数インデックス配列へ置換した `compute_escaped_vregs_into`、`analyze_local_allocs`、および `analyze_uniqueness_and_branchless_reuse` の結果は、置換前の `BTreeSet` および `BTreeMap` 実装と同一の `AllocCon.is_local` 判定、同一の `AllocReuse` 変換、および同一の `OptimizationStats` を出力する。

`I4`: `PassTimingUs` に追加された 5 フィールドの各値は対応するパスが無効または未実行のとき `0` であり、各パスの実行時でも `total_us` を超えない。

`I5`: `languages/haskell` のテストを `RUST_TEST_THREADS=1` で実行したときのテスト合否と検出件数は、スレッド無指定の実行と同じテスト対象集合に対して同一である。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `SsaInst::ConstInt`（入力 `VReg` が 0 個） | コールバックを 0 回呼び出す | `I2` |
| `SsaInst::AllocReuse`（`fields` が 0 個または 5 個以上） | `token` に続いて `fields` 全要素を順序どおりに渡す | `I2` |
| ブロック数 0 の `SsaFunc` および関数 0 個の `SsaProgram` | パニックせず空の解析結果と統計 `0` を返す | `I3` |
| 相互再帰を含む複数関数（引数エスケープ伝播あり） | 不動点反復が従来と同一の `is_local` 集合へ収束する | `I3` |
| `optimize = false` のコンパイル | 追加 5 フィールドがすべて `0` かつ `total_us` 以下になる | `I4` |
| `c-abi` と `emet-frontend` の各 feature 有無を切り替えたビルド | 外部依存ゼロのまま全ターゲットでコンパイルが通る | `I1` |
| `languages/haskell` のテストスイート全件（81 件） | `RUST_TEST_THREADS=1` で停滞せず全件通過する | `I5` |

## 受けいれ条件

`A1`: `cargo check --workspace --locked --all-targets` および `cargo test --workspace --locked --all-targets` が全メンバークレートで通過し、全 `Cargo.toml` の `[dependencies]` に外部クレートが含まれない。

`A2`: `workloads.json` 300 倍規模の `--profile-json` 計測において、`total_us` に対する未計測差分の割合が導入前の `31.3%` から `10%` 未満へ低下し、コンパイル総時間 `total_us` が短縮される。

`A3`: `workloads.json` の全ワークロードで生成される Wasm および ARM64 ネイティブバイナリの実行結果が変更前と一致する。

`A4`: `CARGO_INCREMENTAL=0 cargo check --locked` で `crates/mimoid-wasm` のみを変更した際、`mimoid-ir` および `mimoid-native` の型チェックが再実行されない。

`A5`: `.github/workflows/ci.yml` の `languages` ジョブにおいて、`haskell` が 5 分のジョブタイムアウト内で完了する。

## テスト設計

単体テストおよび統合テストには `adr0105_i<番号>_` および `adr0105_a<番号>_` の命名規則を適用する。

- `adr0105_i1_workspace_has_no_external_dependencies`: 全メンバークレートの `Cargo.toml` を検査し、`[dependencies]` に外部クレートが存在しないことと、ルートクレートの公開シンボルが feature ごとに解決できることを検証する。
- `adr0105_i2_for_each_inst_input_matches_legacy_order`: すべての `SsaInst` バリアント（0 引数、固定引数、可変長 `AllocReuse` と `ApplyClosure` を含む）に対して、列挙される `VReg` 列が仕様どおりの順序で一致することを検証する。
- `adr0105_i3_bitset_escape_and_uniqueness_preserve_local_allocs`: 空関数、単一関数、および相互再帰を含むプログラムに対して、`BitSet` ベースの解析が既存の `is_local` 判定、`AllocReuse` 書き換え、および `OptimizationStats` を再現することを検証する。
- `adr0105_i4_pass_timing_us_tracks_newly_instrumented_passes`: `optimize = false` で追加 5 フィールドが `0` であること、および `optimize = true` で対応パスが実行された際に計測値が記録され `total_us` 以下に収まることを検証する。
- `adr0105_a1_a3_workloads_codegen_equivalence`: `workloads.json` のコンパイル出力と実行結果が、リファクタリング前後で一致することを検証する。
- `adr0105_a5_haskell_tests_complete_with_single_thread`: CI またはローカルスクリプトで `RUST_TEST_THREADS=1 cargo test --manifest-path languages/haskell/Cargo.toml --all-targets` を実行し、停滞せず 81 件が通過することを手で確かめる。

## トレードオフ

ワークスペースを 4 クレートへ分割すると、モジュール間の循環参照を断ち切るために `mimoid-ir` とバックエンド間の公開境界（`pub` 可視性）が広がる。しかし、増分ビルド時の並列性と再チェック範囲の局所化による CI 短縮効果が大きく、内部クレートは `publish = false` 相当の非公開パッケージとして管理できるため許容する。

`inst_inputs` のコールバック化は呼び出し側の記述をクロージャ形式へ変えるが、ヒープ確保と解放の完全除去という利益が上回る。また、`languages/haskell` への `RUST_TEST_THREADS=1` 適用はテスト自体の並列性を捨てる選択であるが、`libpeghs 5c9e704` のスレッド競合が解消されるまでの確実な回避策として採用する。

## 参考文献

- `tett23/mimoid` 調査記録 [2026-12-17-build-and-runtime-speedup-survey.md](../../docs/research/2026-12-17-build-and-runtime-speedup-survey.md)、参照日: 2026-12-17。
- [Cargo.toml](../../Cargo.toml#L1-L14)、[src/lib.rs](../../src/lib.rs#L3-L22)、[src/profiler.rs](../../crates/mimoid-ir/src/profiler.rs#L54-L74)、[src/mssa.rs](../../src/mssa.rs#L2813-L2886)、[src/sym.rs](../../crates/mimoid-ir/src/sym.rs#L402-L498)、[.github/workflows/ci.yml](../../.github/workflows/ci.yml#L219-L223)、参照日: 2026-12-17。
