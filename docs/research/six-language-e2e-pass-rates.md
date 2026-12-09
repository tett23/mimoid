# 6 言語 E2E スイート（公式ベンチマーク・OSS ワークロード）の通過率報告

## 概要

本報告は、Idris 2・OCaml 5・Haskell・Scala 3・F# 8・Koka 3 の 6 言語に対して `mimoid` コンパイラで End-to-End（E2E）のコンパイル・静的リンク・実行検証を行った結果と通過率をまとめたものである。対象とした 12 本の E2E スイート（各言語 2 本）すべてについて、本家コンパイラ／ランタイムの標準出力、`wasm32-unknown-unknown` 実行結果、および `aarch64-apple-darwin` 実行結果が 1 バイトの差異なく一致し、スイート単位の通過率は 12/12（100%）に達した。

この達成は、[ADR 0019](../adr/0019-general-letrec-and-updatable-thunks.md)、[ADR 0020](../adr/0020-float64-bitwise-and-string-primops.md)、[ADR 0021](../adr/0021-mutable-arrays-loops-and-exceptions.md)、および [ADR 0022](../adr/0022-multi-module-linking-and-six-language-e2e.md)（いずれも採択済み `Status: accepted`）で導入したコンパイラ機能群を、最新の `release` ビルドした `mimoid` バイナリ上で再検証して得られた実測値に基づく。外部の各言語フロントエンド変換器と実行ハーネスはリポジトリ外（作業用外部ディレクトリ）に配置し、`mimoid` 本体の外部クレート依存ゼロ（`Cargo.toml` の `[dependencies]` は空）の制約を維持した。

ただし、本検証の各スイートは各言語の公式テストスイートや主要 OSS ライブラリの代表的な計算パターンおよび標準コンテナ・パーサ・エフェクトを移植・構成した評価セットである。言語実装の標準テストスイート全数（数千〜数万ケース）を無改変のまま全量自動実行した計測は未実施であり、全数通過率については未確認である。

## 6 言語の通過率一覧

全 6 言語について、本家ネイティブ／VM 実行を基準出力として `mimoid` の Wasm32 静的ライブラリ（`node` 上でホストランタイムを実行）および AArch64 静的ライブラリ（`cc -O2` リンク＋ホスト C ドライバで実行）の結果を比較した。結果の一覧は次のとおりである。

| 言語（処理系版） | 変換経路 | 公式系スイート結果 | OSS マルチモジュール系結果 | スイート通過率 | 検証した実測出力（完全一致） |
| --- | --- | --- | --- | --- | --- |
| Idris 2 (`0.8.0`) | `--codegen chez` `.ss` 変換 | `IdrisOfficial`: PASS | `IdrisParser`: PASS | 2/2 (100%) | Official: `140\|164\|4\|61\|20580\|1925\|1414213` / Parser: `270` |
| OCaml 5 (`5.5.2`) | `ocamlc -dlambda` 変換 | `OCamlSuite`: PASS | `OCamlMulti1`: PASS | 2/2 (100%) | Multi1: `15 22 83 57 199` / Suite: `1830 6 -1 55 92 1414213 385 94` |
| Haskell (`GHC 9.14.1`) | GHC Core プラグイン `MimoidPlugin` | `HsOfficial`: PASS | `HsMulti`: PASS (3 mod) | 2/2 (100%) | Official: `1415983` / Multi: `575 99` |
| Scala 3 (`3.5.1`) | `scalac` TPD プラグイン | `ScalaOfficial`: PASS | `ScalaMulti`: PASS (3 mod) | 2/2 (100%) | Official: `1415983` / Multi: `800099` |
| F# 8 (`.NET 8.0.428`) | FCS AOT 型付き AST エクスポータ | `FsOfficial`: PASS | `FsMulti`: PASS (3 mod) | 2/2 (100%) | Official: `1415983` / Multi: `800099` |
| Koka 3 (`3.2.9`) | `koka --showicore` 変換 | `KokaOfficial`: PASS | `KokaMulti`: PASS (3 mod) | 2/2 (100%) | Official: `1416082` / Multi: `1220099` |
| **合計** | **6 フロントエンド** | **6/6 PASS** | **6/6 PASS** | **12/12 (100%)** | **全件 Native == Wasm32 == AArch64** |

## 言語別のワークロード内訳と技術要点

### Idris 2 (`0.8.0`)

Idris 2 では、`--codegen chez` が生成する Scheme バックエンド表現（`.ss`）を `MCOR` へ変換し、`IdrisOfficial` と `IdrisParser` の 2 本を通過させた。`IdrisOfficial` は `Data.Vect`・`Data.SortedMap`・`Data.IOArray`・`Data.Buffer`・`Data.IORef`・`tak`・`ack`・`newtonSqrt` を含み、本家 Chez 出力と一致した。`IdrisParser` は `Text.Parser.Grammar` を用いた再帰下降式パーサと文字リスト字句解析から成り、`Expr` / `Tok` の相互再帰・ADT パターンマッチまで Wasm32 と AArch64 の双方で `270` を返した。

### OCaml 5 (`5.5.2`)

OCaml 5 では、`ocamlc -dlambda` 出力からエクスポートスロット表付きで分割コンパイルし、`--link-mcor` を用いたマルチモジュール結合で `OCamlMulti1` と `OCamlSuite` を通過させた。`OCamlMulti1` は `lib_ml` と `main_ml` の 2 モジュールを静的リンクし、クロージャ可変状態・`Array`/`Bytes` ループ・同期例外（`Boom`）・`Effect.Deep`（`Ask`）を実行した。`OCamlSuite` は赤黒木 `rbset_ml`・バイト列パーサコンビネータ `parser_ml`・本体の `suite_ml` の 3 モジュールを静的リンクし、`nqueens 8`・ニュートン法平方根・入れ子 `Effect.Deep` ハンドラ（`match_with` / `try_with`）を含めて本家と一致した。

### Haskell (`GHC 9.14.1`)

Haskell では、`GHC 9.14.1` の Core AST を直接読み取る `MimoidPlugin` を実装し、`HsOfficial` と `HsMulti` を通過させた。`HsOfficial` は `tak(18,12,6)`・`queens 8`・無限リスト遅延篩 `primes`・`newtonSqrt`・`IORef`・`Control.Exception.catch`/`throwIO` を含み、`containers` 由来のアンボックス化多値戻り（`IntQuotRemOp` 等）や遅延サンクの WHNF 強制を通じて `1415983` を返した。`HsMulti` は `Data.Map.Strict`・`Data.Set`・`Control.Monad.State.Strict` を利用する `HsLib`、`Monad`/`Applicative` 型クラスを用いた再帰パーサ `HsParser`、および `HsMain` の 3 モジュールを `--link-mcor` で静的リンクし、本家 `ghc -O2` と一致する `575 99` を出力した。

### Scala 3 (`3.5.1`)

Scala 3 では、`scalac` の `RestoreScopes` 後フェーズから型付き AST（`tpd.Tree`）を取得するコンパイラプラグイン `MimoidScalaPlugin` を作成し、`ScalaOfficial` と `ScalaMulti` を通過させた。`ScalaOfficial` は `tak`・`queensCount(8)`・`Array` と `while` による素数篩・`@tailrec` 付き `Double` 演算 `newtonSqrt`・`try`/`catch`/`throw` を検証し、`1415983` で完全一致した。`ScalaMulti` は特化タプル（`Tuple2$mcII$sp`）・値なし enum シングルトン・再代入可変変数・パーサコンビネータを含む `ScalaLib`・`ScalaParser`・`ScalaMain` の 3 モジュールを静的リンクし、JVM 出力と一致する `800099` を得た。

### F# 8 (`.NET 8.0.428`)

F# 8 では、事前コンパイルした FCS（`FSharp.Compiler.Service.dll`）ベースのエクスポータ `fsharp_to_json.dll` を用い、`FsOfficial` と `FsMulti` を通過させた。`FsOfficial` はカリー化・`DecisionTree` / `DecisionTreeSuccess`（`Join`/`Jump`）・可変変数と `for`/`while` ループ・`Array.zeroCreate`・`failwith` 例外捕捉・浮動小数丸めを含み、`dotnet` 実行と一致する `1415983` を出力した。`FsMulti` は判別共用体赤黒木 `FsLib`・相互再帰 `LetRec` パーサ `FsParser`・`FsMain` の 3 モジュールを `--link-mcor` で静的リンクし、`dotnet` 出力と一致する `800099` を得た。

### Koka 3 (`3.2.9`)

Koka 3 では、`koka --showicore` が出力する型付き Core IR を変換するフロントエンドを構築し、`KokaOfficial` と `KokaMulti` を通過させた。`KokaOfficial` は公式ベンチマーク群（`tak`、`queens-count`、`sieve-sum`、`newton-sqrt`、`with final ctl throw-exn`）に加え、`tail_resumptive`（`fun emit-val` + `local-var` 更新）・`general_cont`（`ctl yield-val` + `resume`）・`abort`（`ctl fail`）の 3 重ネスト代数的エフェクトを実行し、本家出力と一致する `1416082` を得た。`KokaMulti` は `effect state<a>` と赤黒木を持つ `kokalib`・式パーサ `kokaparser`・`kokamain` の 3 モジュールを `--link-mcor` でリンクし、本家と一致する `1220099` を得た。

## E2E 検証を通じて特定・修正したコンパイラ不具合

今回の 6 言語 E2E 構築の過程で `mimoid` 本体のバグを 3 件特定し、それぞれ修正と回帰テストの追加を行った。

1. **Perceus `DropReuse` における `LoadField` 由来値の再利用抑止（[src/mssa.rs](../../src/mssa.rs)）**: GHC コンパイルコードで、`Cons` 構造体のフィールドとして親セルがなお保持している `C#` セル（`LoadField` で取得）を、再利用トークン候補として誤って上書き破壊する不具合を修正した。`FuncBuilder::field_from` による起源追跡を追加し、[multi_module_linking_adr0022.rs](../../tests/multi_module_linking_adr0022.rs) へ回帰テスト `adr0022_i4_field_borrowed_scrutinee_and_nested_thunk_whnf` を追加した。
2. **ネストしたハンドラ間での外側エフェクトのバブルアップ欠落（[src/mcore.rs](../../src/mcore.rs)）**: Koka の 3 重ネストハンドラ検証で判明したバグであり、`lower_handles_in_expr` が外側 `Handle` の捕捉対象 `outer_ops` を無視して `returns_bounce` に最上位関数のフラグ `in_bounce_fn` のみを渡していたため、内側バウンスハンドラが外側の効果を取り逃して `0` を返す問題があった。`outer_ops` と `func_ops` を誘導的に伝播させる `emit_bounce_handle_for_outer` を導入して修正し、[general_effects_adr0012.rs](../../tests/general_effects_adr0012.rs) へ回帰テスト `adr0012_i3_nested_tr_wrapping_general_cont_bubbles_outer_effects` を追加した。
3. **ルート関数を持たないモジュールの全関数削除バグ（[src/mcore.rs](../../src/mcore.rs)）**: `prune_unreachable_funcs` が `is_pub` および `"main"` が 1 つも存在しない単体ライブラリ／IR テストモジュールに対して到達可能ルート 0 個のまま全関数を消去し、`tests/poc_adr0002.rs` の 3 件が失敗していた問題を修正した（`mimoid_entry` のルート追加と、`queue.is_empty()` 時の早期リターン追加）。

## 先行調査からの前進と残課題

先行調査（[公式テスト試行報告](official-testsuite-compilation-trial.md)、[OSS ライブラリ試行報告](oss-libraries-compilation-trial.md)、[Haskell/Scala 評価](haskell-and-scala-poc-evaluation.md)、[F#/Koka 評価](fsharp-and-koka-poc-evaluation.md)、および [OCaml 5 評価](ocaml5-poc-evaluation.md)）で共通ブロッカーとして挙げられていた一般 `LetRec`・更新可能サンク・`Float64`・可変参照と配列・`While`・同期例外・`--link-mcor` 分割コンパイル静的リンクは、[ADR 0019](../adr/0019-general-letrec-and-updatable-thunks.md)・[ADR 0020](../adr/0020-float64-bitwise-and-string-primops.md)・[ADR 0021](../adr/0021-mutable-arrays-loops-and-exceptions.md)・[ADR 0022](../adr/0022-multi-module-linking-and-six-language-e2e.md) の実装により 6 言語すべてで動作を実証できた。

一方、各言語の公式リポジトリ全体のテスト全件実行、任意精度多倍長整数・有理数（`ExactInt`/`Rat`）のフル演算、および各言語処理系への再現可能な組み込みビルド化は今後の課題として残っている（[ADR 0019](../adr/0019-general-letrec-and-updatable-thunks.md)、[ADR 0020](../adr/0020-float64-bitwise-and-string-primops.md)、[ADR 0021](../adr/0021-mutable-arrays-loops-and-exceptions.md)、および [ADR 0022](../adr/0022-multi-module-linking-and-six-language-e2e.md) に関する現行仕様は [仕様書](../specifications.md) および [ロードマップ](../roadmap.md) へ反映済み）。
