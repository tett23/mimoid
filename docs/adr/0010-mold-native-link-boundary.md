# ADR 0010: mold ライブラリ連携用のネイティブ専用リンク境界

Status: accepted

## 文脈

[ADR 0003](0003-tier1-build-targets.md) により、`mimoid` は外部ツールチェーンに頼らず純粋 Rust だけで第 1 級ターゲット 7 環境のバイナリと `--emit obj` オブジェクトを生成できるようになった。
しかし、現行の `src/native/macho.rs` および `src/native/elf.rs` による自己完結出力（`--emit auto` および `--emit exe`）は単一モジュールのみを対象としており、複数の `.o` ファイル、外部 C ドライバ（[benchmarks/driver.c](../../benchmarks/driver.c) など）、静的アーカイブ `.a`、または追加ライブラリを結合するリンク工程は持っていない。
そのため、[scripts/run-benchmarks.sh](../../scripts/run-benchmarks.sh) などの結合経路では外部の `cc` 呼び出しに頼っている。

一方で、[IR 設計と高速化最適化および `mold` ライブラリ利用の試作評価](../research/ir-optimization-and-mold-evaluation.md) では、Rust で書き直された `rui314/mold`（v3.0.0）のライブラリ群を利用する試作を行い、ホストの `aarch64-apple-darwin` 向け複数オブジェクト結合と `x86_64-unknown-linux-musl` 向け ELF64 リンクが実測で高速に動作することを確認した。
同時に、`mold` 本体のグローバル状態、`libc::_exit` による異常終了仕様、`rayon` グローバルスレッドプールの初期化、および多数のネイティブ専用外部依存は、`mimoid` コアが守る「[Cargo.toml](../../Cargo.toml) の依存ゼロ」と「WASI 版 `mimoid.wasm` ビルド互換」と直接衝突することも明らかになった。

したがって本 ADR では、`mimoid` コアの無依存性と全 7 ターゲット横断ビルドを維持したまま、`mold` を Rust ライブラリとして安全に組み込む独立ネイティブクレート境界、サブプロセス呼び出し境界、および CLI 契約を定める。

## 調査した事項

現行コードベースおよびローカルの `rui314/mold`（コミット `84882dcf3a014be860bdbb0bacf01c02477f4825`）を調査し、次の 7 点を一次事実として確かめた。

- [Cargo.toml](../../Cargo.toml) には `[workspace]` セクションがなく `[dependencies]` も空であり、[tests/benchmark_and_valtype_adr0006.rs](../../tests/benchmark_and_valtype_adr0006.rs)（741–751 行）が `[dependencies]` の空維持を不変条件として検証している。
- [.github/workflows/ci.yml](../../.github/workflows/ci.yml)（96–115 行）は `--workspace --locked` で `clippy` と全テストを実行したうえで、`x86_64-unknown-linux-gnu`、`x86_64-unknown-linux-musl`、`aarch64-unknown-linux-gnu`、`aarch64-apple-darwin`、`wasm32-unknown-unknown`、`wasm32-wasip1`、`wasm32-wasip2` の 7 ターゲットすべてに `cargo check` を走らせており、[docs/budgets.md](../budgets.md) は CI 経過時間 300 秒以下を定めている。
- [scripts/build-compiler.sh](../../scripts/build-compiler.sh)（39–42 行）は `mimoid` をネイティブ版に加えて `wasm32-wasip1` 向けの `mimoid.wasm` としてもビルドしており、[src/lib.rs](../../src/lib.rs) は WASI 上でも同一コードで動作する。
- `cargo search mold-elf --limit 5` は `mold-elf = "0.0.0" # Reserved for the mold linker` を返すため、`mold` v3.0.0 のクレート群は crates.io から解決できず、`https://github.com/rui314/mold` の `git` リビジョン固定参照が要る。
  同リポジトリルート `Cargo.toml`（10–13 行）の仕様は `version = "3.0.0"`、`edition = "2024"`、`rust-version = "1.95"`、`license = "MIT"` であり、本環境の `rustc` は `1.100.0` である。
- `mold` の `mold-common`、`mold-elf`、および `mold-macho` は `libc`、`memmap2`、`rayon`、`hashbrown`、`portable-atomic`、`getrandom`、`blake3`、`sha1`、`sha2`、`libz-rs-sys`、`zlib-rs`、`zstd`（`zstd-sys`）に依存し、さらに `elf/build.rs`（25–30 行）がビルド時に `cc` で `c/lto-message.c` をコンパイルする。
  そのため、`mold` クレート群は `wasm32-*` ターゲットではビルドできない。
- `mold/common/error.rs`（15–31 行、63–76 行、124–144 行）は `DEMANGLE`、`COLOR`、`FATAL_WARNINGS`、`SUPPRESS_WARNINGS`、`NOINHIBIT_EXEC`、`HAS_ERROR`、および `OUTPUT_LOCK` をプロセス全体の `static` 変数に置き、`fatal` と `checkpoint` で `libc::_exit(status)`（Windows では `std::process::exit(status)`）を呼ぶ。
  また、`macho/driver.rs`（27–46 行）の `mold_macho::driver::main` は環境変数 `MOLD_NO_FORK` が未設定のとき `fork_child()` を呼び、`elf/driver.rs`（31–35 行、83–114 行）の `mold_elf::driver::main` は `--no-fork` 未指定時の `fork_child()` に加えて `rayon::ThreadPoolBuilder::new()...build_global()` を実行するため、同一プロセス内で 2 回目以降に呼び出すと失敗する。
- [src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs)（470–472 行）および [src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs)（467–468 行）が `--emit obj` で出力するオブジェクトは外部シンボル `calloc` と `free`（Darwin では `_calloc` と `_free`）を参照するため、最終リンク時には C ランタイムライブラリまたは明示的なシンボル定義と組み合わせて解決する必要がある。

## 実装すること

本 ADR では、`mimoid` コアを無依存かつ WASI 互換に保ったまま、次の 3 層で `mold` ライブラリ連携のネイティブリンク境界を実装する。

### 1. 独立ネイティブリンカクレート `linker/`（`mimoid-link`）

ルートの Cargo ワークスペース外に独立クレート `linker/Cargo.toml`（パッケージ名 `mimoid-link`、`edition = "2024"`、`license = "MIT"`）と独立ロックファイル `linker/Cargo.lock` を配置する。

- `linker/Cargo.toml` は `https://github.com/rui314/mold` の固定リビジョン `84882dcf3a014be860bdbb0bacf01c02477f4825` から、ライブラリクレート `mold-elf`、`mold-elf-arm64`、`mold-elf-x86_64`、`mold-macho`、`mold-macho-arm64`、および `mold-macho-x86_64` の 6 つに依存する。
- `linker/src/lib.rs` は `mold_macho::driver::main` および `mold_elf::driver::main` を単一リンク専用プロセス内部から安全に呼び出すディスパッチ関数（`run_cli`）を提供する。
  - `aarch64-apple-darwin` 指定時は、プロセス内 `fork()` を抑止するため `MOLD_NO_FORK=1` を設定し、`mold_macho_arm64::link` と `mold_macho_x86_64::link` を解決するクロージャとともに `mold_macho::driver::main` を起動する。
  - `aarch64-unknown-linux-gnu`、`x86_64-unknown-linux-gnu`、および `x86_64-unknown-linux-musl` 指定時は、`argv` に `--no-fork` を補い、`initial_target` に `"arm64"` または `"x86_64"` を渡して `mold_elf_arm64::link` と `mold_elf_x86_64::link` へ振り分けるクロージャとともに `mold_elf::driver::main` を起動する。
  - `wasm32-*` ターゲット、未知のターゲット指定、出力パス欠落、または入力ファイル欠落が与えられた場合は、`mold` を起動する前に診断メッセージを標準エラー出力へ出して終了コード `2` で終了する。
- `linker/src/main.rs` は `mimoid-link --target <triple> -o <output> <inputs...> [--linker-arg <arg>...]` 形式の CLI を提供し（`--linker-arg` は `-` で始まる後続値もそのまま転送する）、`mold` の `_exit(1)` 終了、グローバル `static` 状態、および `rayon` グローバル初期化を OS プロセス単位で完全に隔離する。

### 2. `mimoid` 本体の CLI 連携境界と既定動作の保全

[src/lib.rs](../../src/lib.rs) および [Cargo.toml](../../Cargo.toml) には外部依存とサブプロセス起動を一切追加せず、`mimoid.wasm` を含む純粋ライブラリ境界をそのまま保つ。

- [src/main.rs](../../src/main.rs) の `mimoid compile` サブコマンドに、`--linker <internal|mold>`（既定値 `internal`）、`--link-input <path>`（複数指定可）、`--link-arg <arg>`（複数指定可）、および `--mimoid-link <path>` を追加する。
- `--linker internal`（既定）または `--linker` 未指定時は従来の挙動を一切変えず、`src/native/` による純粋 Rust 生成（`--emit auto|exe|obj`）を使う。
  ただし、`--linker internal` とともに `--link-input` または `--link-arg` が渡された場合は未対応の組合せとして終了コード `2` で拒否する。
- `--linker mold` 指定時は次の境界規則に従う。
  1. `cfg(target_arch = "wasm32")` の実行環境（`mimoid.wasm` 等）、`--target` への `wasm32-*` 指定、または `--emit obj` との併用は、終了コード `2` と理由を示すエラーメッセージを返して終了する。
  2. ネイティブターゲット 4 種（`aarch64-apple-darwin`、`aarch64-unknown-linux-gnu`、`x86_64-unknown-linux-gnu`、`x86_64-unknown-linux-musl`）では、まず `EmitKind::Obj` で一時 `.o` ファイルを生成する。
  3. 続いて `--mimoid-link <path>`、環境変数 `MIMOID_LINK_BIN`、実行ファイルと同ディレクトリの `mimoid-link`、または `PATH` 上の `mimoid-link` の順でバイナリを探し、見つからない場合は既存の `internal` へ無断フォールバックせず非ゼロ終了エラーを返す。
  4. 見つかった `mimoid-link` を `std::process::Command` でサブプロセス起動し、`--target <triple>`、`-o <out>`、一時 `.o` と各 `--link-input` の入力ファイルパス、および各 `--link-arg` の値を `--linker-arg <arg>` として渡す。
     `mimoid-link` が非ゼロ終了した場合はその標準エラー出力を添えて呼び出し元も非ゼロ終了し、正常終了時は出力バイナリを残して一時 `.o` を削除する。

### 3. CI 境界と既存スクリプトの位置づけ

- `linker/` はルートワークスペースから分離した独立クレートとするため、既存の [.github/workflows/ci.yml](../../.github/workflows/ci.yml) の `cargo test --workspace --locked` および 7 ターゲット横断 `cargo check` の対象に含めず、CI 時間予算 300 秒の既存経路への影響を避ける。
- あわせて [scripts/run-benchmarks.sh](../../scripts/run-benchmarks.sh) や検証用スクリプトから、構築済みの `mimoid-link` を使って複数オブジェクト結合（`workloads.o` と `driver.o`）を実行できる経路を用意できるようにする。

## 実装しないこと

- ルートの [Cargo.toml](../../Cargo.toml) への `[dependencies]` 追加、または `[workspace]` メンバーへの `mold` クレート群の編入。
- `rui314/mold` ソースコードへの独自パッチや、`mold-common` のグローバル `static` および `_exit` 経路の書き換え。
- 既存の `EmitKind::Auto` および `EmitKind::Exe`（純粋 Rust 単一バイナリ生成）の廃止または置換。
- ターゲット別の libc や CRT、macOS SDK の自動検索バンドル（`--emit obj` が要求する外部シンボル解決や C オブジェクト結合は、`--link-input` および `--link-arg` で呼び出し側が明示渡しする）。
- [docs/roadmap.md](../roadmap.md) にある「純粋 Rust リンカの本体統合」や `mimoid.wasm` からのネイティブリンカ呼び出し。

## 不変条件

- I1: ルートの [Cargo.toml](../../Cargo.toml) の `[dependencies]` は空のまま維持され、全 7 つの第 1 級ターゲット（`wasm32-wasip1` を含む）へのビルドと既存の全結合テストが回帰なく通過する。
- I2: `linker/Cargo.toml` と `linker/Cargo.lock` は `rui314/mold` の固定コミット `84882dcf3a014be860bdbb0bacf01c02477f4825` から `mold-elf` 系と `mold-macho` 系ライブラリを解決し、`mimoid-link` 実行時は `MOLD_NO_FORK=1` および `--no-fork` を適用して余分な `fork()` を行わず終了コードを呼び出し元へ返す。
- I3: `mimoid-link` はリンクごとに独立したサブプロセス境界で動作するため、不正な入力や未解決シンボルを含むリンクが失敗しても親プロセス `mimoid` を `_exit` で終了させずエラーとして報告でき、連続および並列のリンク実行でも前回の `HAS_ERROR` や `rayon` グローバル初期化に干渉しない。
- I4: `aarch64-apple-darwin` ホスト上で `mimoid compile ... --linker mold` または `mimoid-link` に対し、対応する C オブジェクト（[benchmarks/driver.c](../../benchmarks/driver.c) の `.o` など）および `-syslibroot` と `-lSystem` を与えてリンクした Mach-O 実行ファイルは実機で起動して期待出力を返す。
- I5: `mimoid-link` は ELF ターゲット（`x86_64-unknown-linux-musl` 等）の `.o` に対して、必要な外部シンボル定義（`--linker-arg --defsym=...` 等）またはオブジェクトと組み合わせてホスト OS を問わず `mold_elf::driver::main` 経由で有効な `ELF 64-bit` 実行ファイルを生成でき、`wasm32-*` ターゲット、`--emit obj` 併用、`--linker internal` と `--link-input` の併用、および `mimoid-link` 未検出時には明示的な非ゼロ終了エラーを返す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `--linker internal`（既定）で任意のモジュールを 7 ターゲットへコンパイル | `mimoid-link` を呼ばず既存の純粋 Rust 生成が成功し、`[dependencies]` は空のままである | I1 |
| `mimoid-link` をビルドし `MOLD_NO_FORK` なしの環境から起動（Mach-O と ELF） | 内部で `MOLD_NO_FORK=1` と `--no-fork` が効き、子プロセスを増殖させずリンク完了または終了コードを返す | I2 |
| 未解決シンボルを含む `.o` を 2 回連続リンクし、3 回目に正当な `.o` をリンク | 最初の 2 回は非ゼロ終了で親 `mimoid` が生存し、3 回目が前回状態に影響されず成功する | I3 |
| `aarch64-apple-darwin` 向け `workloads.o` と `driver.o` に `-syslibroot` と `-lSystem` を添えて `--linker mold`（または `mimoid-link`）で結合 | Mach-O 実行ファイルが出力され、実機実行で期待値を返す | I4 |
| `x86_64-unknown-linux-musl` 向け `.o` に `--defsym=calloc=0` 等を添えて `mimoid-link --target x86_64-unknown-linux-musl` へ入力 | macOS 上でも `ELF 64-bit` 実行ファイルを出力する | I5 |
| `--target wasm32-unknown-unknown --linker mold`、`--emit obj --linker mold`、`--linker internal --link-input x.o`、または存在しない `--mimoid-link` 指定 | パニックやサイレントフォールバックをせず、終了コード非ゼロと理由メッセージで失敗する | I5 |

## 受けいれ条件

- A1: `linker/` 配下に `mimoid-link` クレート（`linker/Cargo.toml`、`linker/Cargo.lock`、`linker/src/lib.rs`、`linker/src/main.rs`）を実装し、`cargo test --manifest-path linker/Cargo.toml --locked` が成功する。
- A2: `tests/mold_link_boundary_adr0010.rs` に `adr0010_i1_...` から `adr0010_i5_...` を検証する結合テストを実装し、CLI 引数拒否、エラー時の親プロセス生存と連続リンク分離、およびホスト Mach-O とクロス ELF64 リンクを自動検証する。
- A3: 実機（`aarch64-apple-darwin`）上で、`mimoid` から `--linker mold` および `mimoid-link` 経由で [benchmarks/workloads.json](../../benchmarks/workloads.json) と [benchmarks/driver.c](../../benchmarks/driver.c) の `.o` をリンクして実行し、期待出力の一致およびリンク動作確認結果を記録する。
- A4: ルート側の `cargo fmt --all -- --check`、`cargo clippy --workspace --locked --all-targets -- -D warnings`、`cargo test --workspace --locked --all-targets`、全 7 ターゲット `cargo check`、`linker/` 側の `cargo fmt --manifest-path linker/Cargo.toml -- --check` と `cargo clippy --manifest-path linker/Cargo.toml --locked --all-targets -- -D warnings`、および `adr-guard` と文書検査がすべて通過する。

## テスト設計

- **TDD 手順**: 実装前に `tests/mold_link_boundary_adr0010.rs` へ `adr0010_i1_...` から `adr0010_i5_...` のテストケースを先に追加し、`--linker` フラグ未定義および `linker/Cargo.toml` 不在による失敗を確認してから実装へ進む。
- **I1（無依存と 7 ターゲット互換）**: ルート [Cargo.toml](../../Cargo.toml) の `[dependencies]` が空であることと、`src/main.rs` 既定経路が外部 `mimoid-link` なしで通ることを既存テストとあわせて確かめる。
- **I2–I5（`mimoid-link` 実動作と異常系分離）**: `linker/` 側テストおよび結合テストでは、不正オブジェクトや未解決シンボルに対する連続エラー呼び出し後に正常リンクが成功すること、および `MOLD_NO_FORK=1` と `--no-fork` 経路が使われることを検証する。
  あわせて、`mimoid` から `mimoid-link` バイナリを呼び出す結合テストにより、Mach-O 実行可能ファイル（`driver.o` と `-syslibroot` と `-lSystem` 併用）の実機実行、ELF64 `x86_64-unknown-linux-musl` オブジェクトからのバイナリ生成（先頭 `\x7fELF` と `objdump` 検証）、およびエラー境界引数（`wasm32` ターゲット、`--emit obj`、`--link-input` と `internal` 併用、不存在パス）をすべて検証する。
- **手動およびスクリプト確認**: 実装後に `linker/` をビルドし、ホスト上での所要時間およびベンチマーク出力と [docs/specifications.md](../specifications.md) および `README` の記述整合を確認する。

## トレードオフ

- **ワークスペース統合ではなく独立クレート + サブプロセス境界を選ぶ理由**: `mold` 群をルートの `[workspace]` へ入れると WASI 系ターゲット（`wasm32-wasip1` 等）の `--workspace` チェックや `mold-common` の `static` / `_exit` / `rayon::build_global()` と衝突する。
  独立クレートとサブプロセス境界に分けることで、`mimoid` コアの無依存性と単一プロセス安定性を無改造の `rui314/mold` に対して保てる一方、`mimoid-link` の実行バイナリサイズと起動コストは発生する。
- **crates.io ではなく Git コミット固定を選ぶ理由**: 調査時点で `mold-elf` は crates.io 上で `0.0.0` の予約のみであり、`v3.0.0` が公開されていないため、リビジョン SHA を固定した `git` 依存と `linker/Cargo.lock` の組み合わせによって再現性を確保する。
  将来 crates.io へ公開された場合は、独立した追補で切り替えられる。

## 参考文献

- [IR 設計と高速化最適化および `mold` ライブラリ利用の試作評価](../research/ir-optimization-and-mold-evaluation.md)
- [ADR 0002: Emet Wasm PoC コンパイラの統合仕様](0002-emet-wasm-poc.md)
- [ADR 0003: 第 1 級ターゲット 7 環境向けコード生成の順次実装](0003-tier1-build-targets.md)
- [ADR 0006: 回帰ベンチマーク基盤と mSSA 値種別（ValType）の導入](0006-benchmark-harness-and-mssa-valtype.md)
- [rui314/mold](https://github.com/rui314/mold)（コミット `84882dcf3a014be860bdbb0bacf01c02477f4825`、`Cargo.toml`、`common/error.rs`、`elf/driver.rs`、`macho/driver.rs`）
