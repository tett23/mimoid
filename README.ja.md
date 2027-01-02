# mimoid

`mimoid` は、関数型言語に特化した Rust 製のコンパイラバックエンドである。
LLVM に依存せず、LLVM の最適化手法を取り入れながら、純粋関数と不変データを前提にした最適化を突き詰めることを目指す。

[English README](README.md)

英語版が正である。
README.ja.md はその日本語訳である。

## 状態

現在は `Cargo.toml` の外部依存を持たない純粋 Rust 製の組み込み可能なコンパイラバックエンドとして、`mcore-ir v1/v2`（`MCOR`）入力と拡張 Emet（型クラス、依存型、ユーザー定義 Algebraic Effect）を第 1 級ターゲット全 9 環境向けにコンパイルできる。
最適化および実行基盤として、`mCore` と `mSSA` の最適化（DCE、制御フローの圧縮、整数算術再結合、およびコンパイラ全体のシンボル ID インターン高速化）、単一バウンスクロージャ統合による自動 CPS とトランポリン変換、一般 `LetRec` と更新可能サンク（`TAG_THUNK`）、非ボックス化 `Float64`、ビット演算、拡張文字列演算、可変プリミティブ、`While`、同期例外（`Throw` と `TryCatch`）、決定論的燃料および再帰深さ計量、到達可能コンストラクタ選別 `AbiManifest` とライブラリ出力、組み込みコンパイル/IR/サイズプロファイラ（`--profile`、`--profile-json`）、ならびに複数 `MCOR` 静的リンク（`mimoid link`、`--link-mcor`）を備えている。
各言語のコンパイラは、`--proofs <file>` を渡すと、mCore の関数についての Lean の証明と、TLA+ の仕様を検査してから出力を置く（[仕様書](docs/specifications.md)）。
設計判断と不変条件は `docs/adr/`、現在の仕様は [docs/specifications.md](docs/specifications.md)、今後の課題は [docs/roadmap.md](docs/roadmap.md) に置く。

- [仕様書](docs/specifications.md)
- [ロードマップ](docs/roadmap.md)
- [LLVM の最適化手法と純粋性と可変性制限による高速化の調査](docs/research/llvm-optimizations-and-purity.md)
- [対象言語とバックエンド構成の調査](docs/research/target-languages-and-backend-architecture.md)
- [最適化手法の考案と LLVM パスの取捨選択に関する調査](docs/research/optimization-techniques-and-llvm-triage.md)
- [mimoid 最適化コンパイラバックエンド仕様案](docs/research/backend-specification-draft.md)
- [Haskell と Scala のコンパイル実現要件と公式コンパイラ調査](docs/research/haskell-and-scala-compilation-survey.md)
- [Haskell と Scala の PoC 実装による接続方式の実測評価](docs/research/haskell-and-scala-poc-evaluation.md)
- [公式コンパイラテストスイートを用いた GHC と Scala 3 のコンパイル検証](docs/research/official-testsuite-compilation-trial.md)
- [Haskell と Scala 3 の OSS ライブラリを用いたコンパイル検証](docs/research/oss-libraries-compilation-trial.md)
- [IR 設計と高速化最適化および mold ライブラリ利用の試作評価](docs/research/ir-optimization-and-mold-evaluation.md)
- [mimoid において不要な LLVM IR 要素と必要な特有最適化の整理](docs/research/llvm-ir-unneeded-elements.md)
- [mimoid の設計原則、IR 体系、高速化手法、および LLVM への優位性の総括](docs/research/mimoid-ir-optimizations-and-llvm-advantages.md)
- [6 言語 E2E スイート（公式ベンチマークと OSS ワークロード）の通過率報告](docs/research/six-language-e2e-pass-rates.md)
- [Emet の実行とコンパイルおよびフロントエンドのプロファイリング結果と高速化候補](docs/research/emet-and-mimoid-profiler-optimization-candidates.md)
- [IR 最適化、生成コードサイズ、およびコンパイル速度の計測ベースライン](docs/research/ir-optimization-size-and-compile-speed-baseline.md)
- [6 言語の人気ライブラリを用いたコンパイル検査](docs/research/six-language-popular-library-compilation-trial.md)
- [人気ライブラリの上流テスト](docs/specifications.md#人気ライブラリの上流テスト) の台帳、依存ロック、結果照合

最適化を有効にし、燃料計量を無効にした場合、mSSA のデッド命令除去は作業リストで未使用の命令列を取り除く（[ADR 0044](docs/adr/0044-mssa-worklist-dead-instruction-elimination.md)）。

## 対象言語と方針

対象言語は、次の 7 言語である。

- Emet（[tett23/golem](https://github.com/tett23/golem) 内の関数型言語）
- Haskell、Scala 3、OCaml 5、F# 8、Koka 3、および Idris 2（`languages/` 配下の独立 `libpeghs` `b4d5179` 組み込みコンパイラおよび `MCOR` 静的リンク経由で E2E 検証済み、[ADR 0086](docs/adr/0086-integrate-peg-hs-head.md)、[ADR 0094](docs/adr/0094-update-peg-hs-head-5c9e704.md)、[ADR 0123](docs/adr/0123-update-peg-hs-head-7b924e0.md)、[ADR 0141](docs/adr/0141-update-peg-hs-head-4ced2f0.md)、[ADR 0154](docs/adr/0154-update-peg-hs-head-758ba17.md)、[ADR 0254](docs/adr/0254-update-peg-hs-head-b4d5179.md)、および [six-language-e2e-pass-rates.md](docs/research/six-language-e2e-pass-rates.md) を参照）

Scala 3 では、枝やコレクションの要素に含まれる `Int` の定数について、Scala 3.5.0 と同じ数の型の推論を行う。たとえば、`val x = if b then 1 else 2.0` の `x` は `Double` になる。[ADR 0346](docs/adr/0346-give-int-constants-the-type-of-the-other-branches.md) を参照。

これらの言語に対し、可変性のサポートを弱めて純粋関数の割合と不変性の保証を高めることで、不要な分岐や投機的実行を抑えた高速化を狙う。

## 第 1 級ターゲット

`mimoid` は、次の 9 つのターゲットを第 1 級として扱う。

- `x86_64-unknown-linux-gnu`
- `x86_64-unknown-linux-musl`
- `aarch64-unknown-linux-gnu`
- `aarch64-apple-darwin`
- `x86_64-pc-windows-gnu`
- `x86_64-pc-windows-msvc`
- `wasm32-unknown-unknown`
- `wasm32-wasip1`
- `wasm32-wasip2`

Wasm の通常最適化では、燃料計量を無効にしている場合に、単純な制御フローを構造化した分岐とループとして出力する。
ほかの複数ブロック関数はディスパッチ方式で出力する（[ADR 0046](docs/adr/0046-wasm-structured-simple-control-flow.md)）。

自分を強制したサンクは、フロントエンドが `FrontendCoreModule.origins` で渡した出自とともに報告する。ネイティブと `wasm32-wasip1` の実行形式はその文面を標準エラー出力に書いて終了コード `70` で終わり、ライブラリは `__mimoid_last_error_origin` を公開する。`FrontendCoreModule.cafs` に挙げたトップレベルの 0 引数関数は、大域のサンクセルで実行ごとに高々一度だけ評価する。マルチスレッドの Wasm の出力で一つのメモリを共有するインスタンスどうしでも同じである。例外を捕まえないまま `main` から戻った実行形式は、`mimoid: runtime error 9: uncaught exception` を標準エラー出力に書いて終了コード `70` で終わる。Windows の実行形式は終了コードだけを設定する（[ADR 0167](docs/adr/0167-report-uncaught-exceptions.md)）。ライブラリの公開関数から例外が抜けると、`__mimoid_last_error` は `9` を返す（[ADR 0193](docs/adr/0193-report-exceptions-that-leave-library-functions.md)）。`ConcurrencyMode::SingleThread`（既定）で作ったネイティブのライブラリはどのスレッドから呼んでもよいが同時に呼んではならず、同時に入った二つ目のスレッドは `mimoid: concurrent call into a single-threaded library` を標準エラー出力へ書いて `abort` を呼ぶので、並行して呼ぶホストは `ConcurrencyMode::MultiThread` で作る（[ADR 0194](docs/adr/0194-stop-concurrent-calls-into-single-thread-libraries.md)）。[ADR 0161](docs/adr/0161-report-cyclic-thunk-with-frontend-origin.md)、[ADR 0162](docs/adr/0162-caf-global-thunk-cells.md)、[ADR 0168](docs/adr/0168-amend-caf-cells-and-cyclic-origin-lookup.md) を参照。

コード生成が実装する名前と引数の数の組（`BACKEND_BUILTINS`）に無い `BuiltinCall` は、定数 `0` にならず、`unknown builtin '<名前>' with <引数の数> argument(s)` の `CompileErrorKind::Lowering` でビルドが失敗する。組み込み `__match_fail` と `__assume_fail` は実行を止め、ネイティブと `wasm32-wasip1` の実行形式は `mimoid: runtime error 7: match failure`（`__assume_fail` では `mimoid: runtime error 8: assumption failed`）を標準エラー出力に書いて終了コード `70` で終わる。[ADR 0163](docs/adr/0163-reject-unknown-builtins-and-abort-on-match-failure.md) を参照。

正確な整数は、メモリーに収まる `2^32` ビット以下の値を持つ。上限を超える計算は実行を止め、ネイティブと `wasm32-wasip1` の実行形式は `mimoid: runtime error 6: numeric overflow` を標準エラー出力に書いて終了コード `70` で終わる。メモリーが足りないときの文面は `mimoid: runtime error 4: out of memory` である。フロントエンドは、`__numeric_overflow`、`__division_by_zero`、`__integer_out_of_range`、`__fixed_width_overflow` で、同じように実行を止められる。生の `Div`、`Mod`、`FloatToInt` は止まらず、どのターゲットでも同じ値になる。[ADR 0170](docs/adr/0170-report-numeric-failures.md) と [ADR 0185](docs/adr/0185-remove-the-4096-bit-limit-of-exact-integers.md) を参照。Unicode のスカラー値だけを文字とする言語のフロントエンドは、数がスカラー値でないとき、`__invalid_char` で実行を止められる。文面は `mimoid: runtime error 13: character is not a Unicode scalar value`、終了コードは `70` である。[ADR 0191](docs/adr/0191-stop-on-invalid-characters.md) を参照。mimoid に実装の無いものを使うプログラムは、フロントエンドが `__unsupported` で止める。例外のハンドラーはこれを捕まえず、文面は `mimoid: runtime error 14: unsupported operation` である。[ADR 0259](docs/adr/0259-stop-on-unsupported-externals.md) を参照。

Haskell のフロントエンドでは、`Float` は `Double` の別名でなく、結果を binary32 に丸める独立した型である。`Rational` は `Double` の別名のままである（[ADR 0169](docs/adr/0169-make-haskell-float-binary32.md)）。

Haskell の文字と文字列のリテラルは、GHC と同じく、サロゲートを含む `0` から `0x10FFFF` までの番号を受け付ける。`Text` のリテラルはサロゲートを `U+FFFD` に変え、`0xFF` を超える文字を書いた `"…"#` はビルドの誤りになる（[ADR 0213](docs/adr/0213-keep-surrogates-in-haskell-literals.md)）。

## 開発

クローン後、Git のフックを有効化する。

```sh
git config core.hooksPath .githooks
```

pre-commit フックは [adr-guard](https://github.com/tett23/adr-guard) を使い、コミット済みの ADR が書き換えられていないかを検査する。CI では [adr-guard v0.18.0](https://github.com/tett23/adr-guard/releases/tag/v0.18.0) を使う。
CI はドキュメント検査（`.github/workflows/docs.yml`）とコード検査（`.github/workflows/ci.yml` の `changes`、`rust`、`build-languages`、`languages`、`haskell-e2e`、`language-tests` 各ジョブと `ci` ゲート）を分離し、ビルド入力外の文書ファイル（`docs/` 配下、ルート直下の文書ファイル、および `languages/*/` 直下の `README*` や `*.md` や `docs/` 配下）または独立ファジングパッケージ `fuzz/` 配下だけを変更した場合はビルドとテストを省略する。
また `.github/workflows/ci.yml` はプルリクエストおよび `main` ブランチへのプッシュで追い越された古い実行を自動キャンセルし、`nightly.yml`、タグリリース、および `docs.yml` のプッシュ検査は最後まで実行する（[ADR 0478](docs/adr/0478-cancel-superseded-main-ci-runs.md)）。
また `languages/<lang>/` 配下の非文書ファイルだけを変更した場合は変更された言語クレートのみを `build-languages` で OS ごとに 1 回だけコンパイルしてテストバイナリを共有し（[ADR 0479](docs/adr/0479-share-compiled-test-artifacts-across-ci-shards.md)）、通常 CI の `macos-15` 投入数を Darwin 固有検証と代表実行に絞って `ubuntu-latest` と `nightly.yml` で全量検証を保ちつつ（[ADR 0480](docs/adr/0480-rightsize-macos-ci-shards-and-linux-offload.md)）、SHA 固定の `actions/cache` v6 と `main` 限定保存の `Swatinem/rust-cache` を併用する（[ADR 0481](docs/adr/0481-add-rust-build-cache-and-unify-cache-actions.md)）。
通常 CI の実行時間予算は 300 秒であり、[docs/budgets.md](docs/budgets.md) に定義している。
加えて、`CI` の既定ブランチ実行完了後は `.github/workflows/budget-report.yml` が全ジョブの合計計算時間（3600 秒以下）と `macos-15` 最大キュー待ち時間（900 秒以下）を [docs/budgets-ci-run.md](docs/budgets-ci-run.md) に基づいて事後監視し、超過を `budget-violation` issue に記録する（[ADR 0482](docs/adr/0482-track-ci-total-compute-and-queue-metrics.md)）。

ビルドとテストは Cargo で実行する。
また、`scripts/build-compiler.sh` でスタンドアロンコンパイラ（`target/compiler/emetc`）を、`scripts/build-languages.sh` で `languages/` 配下の 6 言語独立コンパイラバイナリ群を生成し、`--target` と `--emit` で外部リンカなしのクロスコンパイルを実行できる。
さらに独立パッケージ `fuzz/` に対して `sh scripts/fuzz.sh --smoke 5` でカバレッジ駆動のスモークファジングを実行できる。
コアの依存ゼロ方針を保ったまま `rui314/mold` ライブラリで複数オブジェクトや外部ライブラリをリンクする場合は、独立クレート `linker/`（`mimoid-link`）をビルドして `--linker mold` から利用する。
他言語フロントエンドおよび組み込みホストは、`--input-format mcore-ir` からバイナリ形式 `mcore-ir v1/v2`（`MCOR`）を入力し、`mimoid link` または `mimoid compile --link-mcor` で複数モジュールを静的リンクでき、クレートルート `mimoid` の API（`CompileOptions::for_embedding`、`compile_frontend_core`、`compile_frontend_cores`、`link_frontend_modules`、`link_mcore_binaries`、`compile_mcore_binary`、`compile_mcore_binaries`、および `AbiManifest`）で直接呼び出し、`--emit staticlib` や `--emit sharedlib` で組み込みライブラリを生成できる。

MCOR v2 では、フロントエンドがエフェクトの型引数を操作名とは別に渡せる。多相関数を呼ぶときに具体化した型引数は、ハンドラの選択まで保持する（[ADR 0456](docs/adr/0456-pass-effect-identity-separately-from-operation-names.md)）。

Emet フロントエンドでは、`compile` と `lower-emet` に `--input-format ast-cbor` を指定すると、標準入力またはファイルから Emet AST 1 モジュールを逐次読み取る。
`lower-emet` は JSON または CBOR で入力された AST を `MCOR` バイナリへ変換する。
`mimoid` の引数なし起動および `mimoid help [<SUBCOMMAND>...]` は人間向けヘルプを出力し、`mimoid help [<SUBCOMMAND>...] --ai` は機械可読な JSON ヘルプ（`schema_version: "1"`）を出力する。
`--no-default-features` では Emet フロントエンドとその AST デコーダを除外する。
`--features c-abi` と [include/mimoid.h](include/mimoid.h) で C ABI ライブラリとしてリンクできる。

```sh
cargo test --all-targets
cargo test --locked --all-features --all-targets
cargo test --locked --no-default-features --lib --bins --test frontend_core_ir_adr0011 --test binary_mcore_and_crate_api_adr0016 --test host_effects_metering_and_embed_abi_adr0018 --test fuzz_regression_adr0026 --test runtime_and_codegen_speed_adr0027 --test builtin_profiler_adr0028 --test reachable_abi_ctors_adr0029 --test mssa_dce_reassoc_and_valtype_adr0030 --test symbol_interning_speed_adr0031 --test cps_trampoline_consolidation_adr0032
cargo test --manifest-path linker/Cargo.toml --locked
sh scripts/build-compiler.sh
sh scripts/run-benchmarks.sh --quick
sh scripts/fuzz.sh --smoke 5
cargo run --release -- compile benchmarks/workloads.json -o /tmp/workloads.wasm --profile
./target/compiler/emetc examples/showcase.emet -o /tmp/showcase.wasm --target wasm32-wasip2
```

## 配布パッケージ

[GitHub Releases](https://github.com/tett23/mimoid/releases) では Apple Silicon macOS（`.tar.gz`）、x86-64 Linux（`.tar.gz`）、および x86-64 Windows（`.zip`）向けのアーカイブを配布する。
macOS と Linux の各アーカイブの `bin/` には、Emet、Haskell、Scala 3、OCaml、F#、Koka、Idris 2 のコンパイラを収録する。
Windows アーカイブには、上流 `peg-hs` / `libpeghs` が Windows に対応するまで `mimoid.exe` と `mimoid.wasm` を収録する。
アーカイブは `SHA256SUMS` と照合し、同梱の文書で実行時依存を確認できる。

## License

[MIT](LICENSE)
