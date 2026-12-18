# ADR 0117: `languages/emet` のネイティブターゲット対応・並列ビルド化と未使用依存解消

Status: accepted-pending

## 文脈

[ADR 0112](0112-languages-emet-stdlib-build.md) により追加された `languages/emet`（`mimoid-emet`）は、[Emet 標準ライブラリビルドの網羅性・コード分析・計測](../research/2026-12-18-emet-stdlib-build-coverage-and-measurement.md) において Emet 標準ライブラリ `86` ファイル中 `84/86` を `.mcor` および `.wasm` へ変換できた。
しかし、同調査で次の 3 つの課題が見つかった。

1. `languages/emet/src/lib.rs:248-254` の `format_emit_args` は `"mcor"` / `"mcore-ir"`・`"wasm"`・`"json"` のみを受け付け、ネイティブターゲット（`obj`、`staticlib`、`exe`）や `wasi` を直接指定できない（未知の形式もエラーにならず `"mcore-ir"` へフォールバックする）。
2. `languages/emet/src/lib.rs:231-234` が `86` ファイルごとに `emet` プロセスを直列起動しているため、`mimoid` 本体のコンパイル（約 `0.39` s）に対してプロセス起動・パース初期化が支配的となり、`120.01` s（`2026-12-18` 再計測では `143.58` s）を要している。
3. `languages/emet/Cargo.toml:10` の `mimoid-lang-common` 依存が未使用のまま残っており、ビルド時に `unused dependency` 警告が発生する。

本 ADR は、`languages/emet` の `--target` / `--emit` 対応、並列ビルド（`--jobs`）による高速化、および未使用依存の削除を定める。

## 調査した事項

- `languages/emet/src/lib.rs:215-290` と `languages/emet/src/main.rs:14-60` を確認し、`EmetStdlibConfig` に `target` および並列数（`jobs`）のフィールドがなく、`build_stdlib` が `sources.iter().map(...)` で直列実行していることを確かめた。
- `languages/emet/Cargo.toml:9-10` には `mimoid` と `mimoid-lang-common` が宣言されているが、`languages/emet/src/` 配下から参照されていない。

## 実装すること

### 1. `--target` / `--emit` の追加と厳格な検証

- `EmetStdlibConfig` と `mimoid-emet` CLI に `--target <TRIPLE>` および `--emit <KIND>`（`mcor`、`wasm`、`wasi`、`obj`、`staticlib`、`exe`、`json`）を追加し、`emet build --target ... --emit ...` へそのまま引き渡す。
- `--format` は後方互換のため維持しつつ、未知の形式・`--emit`・`--target` が渡された場合は黙ってフォールバックせず終了コード `2` でエラーを返す。

### 2. `std::thread::scope` による並列コンパイル（`--jobs`）

- `EmetStdlibConfig` と CLI に `jobs: usize`（`--jobs <N>`、既定値は `std::thread::available_parallelism()` 上限 8 程度、最小 1）を追加し、`build_stdlib` で `sources` をワーカーへ割り振って並列にコンパイルを実行する。
- 結果 `EmetBuildReport.results` は入力 `sources` の辞書順を保持して決定的に格納する。

### 3. 未使用依存の削除

- `languages/emet/Cargo.toml` から未使用の `mimoid` / `mimoid-lang-common` 依存を削除し、`cargo build -p mimoid-emet` で `unused dependency` 警告がゼロになるようにする。

## 実装しないこと

- `tett23/emet` 本体側の `List.emet` / `Read.emet` 修正（`tett23/emet` 側の提案 ADR で扱う）。
- `emet` 単一プロセス内バッチコンパイルサブコマンドの追加（まず並列起動で計測し、不足があれば別 ADR とする）。

## 不変条件

- I1: `build_stdlib` を `jobs = 1` と `jobs > 1` の双方で実行したとき、`EmetBuildReport` の `total`、`passed`、`failed`、および `results` の順序と各成否が完全に一致する。
- I2: 未知の `--format` または `--emit` を渡したとき、`mimoid-emet` はフォールバックせず終了コード `2` を返す。
- I3: `--emit obj` および `--target` を指定したとき、出力ディレクトリに `.o` 等のターゲット成果物が生成される。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `jobs = 1` と `jobs = 4` で `stdlib` をビルド | レポート内容と順序が完全に一致する | I1 |
| `--format unknown` で実行 | 終了コード `2` でエラー終了する | I2 |
| `--emit obj --target aarch64-apple-darwin` で実行 | `.o` ファイルが生成される | I3 |

## 受けいれ条件

- A1: `languages/emet` の `cargo test --locked --all-targets` および `cargo clippy --all-targets --locked -- -D warnings` が警告ゼロで通過する。
- A2: 並列実行（既定 `jobs`）での `stdlib` ビルド時間が `jobs = 1`（`143.58` s 実測）より大幅に短縮される。

## テスト設計

- `languages/emet/src/lib.rs` の単体テストに、`adr0117_i1_parallel_results_match_sequential`、`adr0117_i2_rejects_unknown_format_and_emit`、および `adr0117_i3_native_target_and_emit_args` を追加する。

## トレードオフ

- `std::thread::scope` による並列化は `Cargo.toml` への新規クレート追加なしで実装でき、プロセス起動待ちをコア数分に重ねて短縮できる。

## 参考文献

- [ADR 0112: `languages/emet` による Emet 標準ライブラリビルド](0112-languages-emet-stdlib-build.md)
- [`languages/emet` による Emet 標準ライブラリビルドの網羅性・コード分析・計測](../research/2026-12-18-emet-stdlib-build-coverage-and-measurement.md)
