# `languages/emet` による Emet 標準ライブラリビルドの網羅性・コード分析・計測

## 概要

本調査は、`ADR 0112` により追加した `languages/emet`（`mimoid-emet`）が Emet 標準ライブラリおよび `mimoid` の全コンパイル経路をどこまで網羅しているかをコード分析と実測により明らかにするために実施した。

実測の結果、`mimoid-emet` 単体は **`--format mcor`**（`120.01` 秒）および **`--format wasm`**（`110.07` 秒）の双方で Emet 標準ライブラリ `86` ファイル中 **`84/86`** を通過した。さらに生成された `84` 個の `.mcor` ファイルを `target/release/mimoid compile` へ入力したところ、**全 7 つの第 1 級ターゲット**（`wasm32` 3 種、`aarch64` 2 種、`x86_64` 2 種）すべてで **`84/84`（`0.38s`–`0.41s`/ターゲット）** が通過した。一方、`mimoid-emet` 自体はネイティブターゲット（`obj` / `staticlib` / `exe`）を直接選択する手段を持たず、`languages/emet/Cargo.toml` の未使用依存警告（`mimoid-lang-common`）および取得先 `languages/emet/lib/Cargo.toml` 内の旧 `mimoid` リビジョン固定という課題が見つかった。残る失敗 `2` 件（`List.emet` と `Read.emet`）はいずれも `tett23/emet` フロントエンド側の既知問題（`E02103`・`E02114`）である。

未確認事項として、コンパイルされた `84` モジュールに対する Wasm/ネイティブ実行時テスト、および `EMET_BIN` 非指定・キャッシュ無し初回ビルド時のネットワーク取得時間は対象外としている。

## 範囲と方法

- **基準リビジョン**:
  - `tett23/mimoid`: `ea8ad3d`（`ADR 0112` 統合済み `main`）
  - `tett23/emet`: ローカル `main` と `origin/main` を `--no-ff` マージのうえ `origin/main` へプッシュ済み（`e541e01`、かつ `EMET_REV` の `8df6521ce41642405f58c0b283e2ea4774ae4651` を祖先に含む）
  - `libpeghs` / `peg-hs`: `5c9e7040092eca6a0a7844a957aa81eaf4e2c44d`
- **実行環境**: macOS (`arm64`)、`/usr/bin/time -p` および Python `time.time()` による実測。

## 詳細

### 1. コンパイル網羅性

```mermaid
flowchart LR
  Stdlib["languages/emet/lib/stdlib/*.emet (86 files)"] -->|"mimoid-emet --format mcor (120.01s)"| Mcor["84/86 .mcor (FAIL: List, Read)"]
  Stdlib -->|"mimoid-emet --format wasm (110.07s)"| WasmDirect["84/86 .wasm (FAIL: List, Read)"]
  Mcor -->|"mimoid compile (7 Tier-1 targets)"| AllTargets["84/84 on all 7 targets (0.38-0.41s each)"]
  Stdlib -.->|"mimoid-emet 直接指定なし"| Gap["Obj / StaticLib / Exe / WASI 出力未対応"]
```

| 経路・ターゲット | 出力形式 | 総数 | 成功 | 失敗 | 所要時間 | 備考 | 根拠 |
| --- | --- | ---: | ---: | ---: | ---: | --- | --- |
| `mimoid-emet --format mcor` | `mcore-ir` (`.mcor`) | 86 | 84 | 2 | `120.01` s | 1 ファイルあたり約 `1.40` s | `[P1]` |
| `mimoid-emet --format wasm` | `wasm32-unknown-unknown` | 86 | 84 | 2 | `110.07` s | 1 ファイルあたり約 `1.28` s | `[P1]` |
| `mimoid compile` (`wasm32-unknown-unknown`) | `auto` (`.wasm`) | 84 | 84 | 0 | `0.39` s | `.mcor` 入力 | `[P2]` |
| `mimoid compile` (`wasm32-wasip1`) | `auto` (`.wasm`) | 84 | 84 | 0 | `0.38` s | `.mcor` 入力 | `[P2]` |
| `mimoid compile` (`wasm32-wasip2`) | `auto` (`.wasm`) | 84 | 84 | 0 | `0.38` s | `.mcor` 入力 | `[P2]` |
| `mimoid compile` (`aarch64-apple-darwin`) | `obj` (`.o`) | 84 | 84 | 0 | `0.38` s | `.mcor` 入力 | `[P2]` |
| `mimoid compile` (`aarch64-unknown-linux-gnu`) | `obj` (`.o`) | 84 | 84 | 0 | `0.38` s | `.mcor` 入力 | `[P2]` |
| `mimoid compile` (`x86_64-unknown-linux-gnu`) | `obj` (`.o`) | 84 | 84 | 0 | `0.38` s | `.mcor` 入力 | `[P2]` |
| `mimoid compile` (`x86_64-unknown-linux-musl`) | `obj` (`.o`) | 84 | 84 | 0 | `0.41` s | `.mcor` 入力 | `[P2]` |

### 2. コード分析

1. **`languages/emet/src/lib.rs` のフォーマット限定（`L248-254`）と直列実行（`L231-234`）**:
   `format_emit_args` は `"mcor"` / `"mcore-ir"`・`"wasm"`・`"json"` のみを受け付け、未知の形式は警告なしに `"mcore-ir"` へフォールバックする。WASI やネイティブ（`obj` / `staticlib` / `exe`）を `mimoid-emet` 単体で直接指定できない。また、`compile_single_file`（`L257-290`）が `86` ファイルごとに `emet` プロセスを直列起動しているため、`mimoid` 本体の処理時間（約 `0.39` s）に対してプロセス起動・パース初期化コストが支配的（約 `110`–`120` s）になっている。
2. **`languages/emet/Cargo.toml` の未使用依存警告（`L9-10`）**:
   `mimoid` と `mimoid-lang-common` が宣言されているが、`src/lib.rs` および `src/main.rs` から直接参照されておらず、`cargo build` 時に `unused dependency 'mimoid-lang-common'` の警告が出る。また、取得された `languages/emet/lib/Cargo.toml` は `mimoid` を旧リビジョン `bd58e529` でピン留めしているため、`mimoid` ワークスペース側の最新実装を自動では使わない（ローカルソースは `FetchedManifest` ステージでビルドされる）。
3. **残る 2 件の失敗箇所（`tett23/emet` 側）**:
   - `stdlib/List.emet:27:5`: `where { go n [] = n; go n (_ : rest) = go (n + 1) rest }` において、`emet/src/pattern.rs:863` が多引数ローカル関数の節を個別に網羅性検査し `E02103: non-exhaustive patterns in go: missing case _ (_ : _)` として誤拒否している。
   - `stdlib/Read.emet:6:13`: `readInt s = read s` に対し、標準環境内に `instance Read Int` が存在しないため `E02114: no instance for Read Int` で失敗する。

## 再現と残る問い

```sh
LIBPEGHS=/Users/tett23/.local/opt/emet-peg-hs-5c9e704/lib/shared/libpeghs.dylib \
PEG_HS=/Users/tett23/.local/opt/emet-peg-hs-5c9e704/bin/peg-hs \
  /usr/bin/time -p ./languages/emet/target/release/mimoid-emet \
  --lib-dir languages/emet/lib --format mcor --out-dir /tmp/emet-cov-mcor
```

1. `languages/emet` でネイティブ（`--target` / `--emit obj`）もカバーし、1 ファイルごとのプロセス起動をまとめて高速化する必要があるか。
2. `tett23/emet` の `pattern.rs`（`where` 節の複数等式グループ化）と `Read Int` インスタンスを追加して `86/86` 完全通過を目指すか。

## 参考文献

- `[P1]` `tett23/mimoid` `languages/emet/src/lib.rs:215-290`、`languages/emet/Cargo.toml:1-10`、コミット `ea8ad3d`、参照日: 2026-12-18。
- `[P2]` `tett23/mimoid` `./target/release/mimoid compile` による 7 ターゲット実測（`2026-12-18`）。
- `[P3]` `tett23/emet` `stdlib/List.emet:24-29`、`stdlib/Read.emet:1-9`、`src/pattern.rs:863`、コミット `e541e01`、参照日: 2026-12-18。
