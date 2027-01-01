# ADR 0367: 固定した OCaml PPX でインライン試験を展開する

Status: accepted-pending {"depends":["docs/adr/0358-build-upstream-test-dependency-graphs.md"]}

## 文脈

[ADR 0114](0114-ocaml-stdlib-100-percent-compilation.md) は、OCaml フロントエンドに一般の PPX マクロ展開を組み込むことを対象から外した。
[ADR 0357](0357-run-pinned-popular-library-test-suites.md) の上流試験には、PPX がライブラリの宣言とインライン試験の入口を生成するものがある。
この提案では、版を固定した PPX と試験ランナーを [ADR 0358](0358-build-upstream-test-dependency-graphs.md) の生成ノードとして扱い、展開後の試験を mimoid でコンパイルする。

## 調査した事項

固定版のライブラリを単一ファイルずつ `--emit mcor` で調べた集計では、OCaml の最初の診断に「非対応の拡張」と分類した事例が 248 件あった。
この分類は、そのファイルを現在の mimoid が最初に拒んだ理由を表す。
各拡張の展開に必要な PPX や、展開後にコンパイルできる件数は、この集計からは分からない。

固定版 Bonsai `3a02b5736fcb4aace7a973bec0ad17dc046afdfe` の `graph_info.ml` には、`let%expect_test`、`[%expect]`、`[%bin_digest: t]` が同じ試験内に出る。
コミット [`1726b9d46b54`](https://github.com/tett23/mimoid/commit/1726b9d46b54f0a10393ddb0f71582c25d02cdf0) の試験用ビルドで `mimoid-ocaml <src/graph_info.ml> --emit mcor -o <一時出力>` を実行すると、12 行目から 14 行目の三つを `unsupported extension` と報告し、終了コード 1 を返した。
`let%expect_test` と `[%expect]` だけを持つ独立 fixture でも、同じコマンドは二箇所を報告して終了コード 1 を返した。
この調査では PPX の展開とランナーの実行は行っていない。 [Bonsai の graph_info.ml](https://github.com/janestreet/bonsai/blob/3a02b5736fcb4aace7a973bec0ad17dc046afdfe/src/graph_info.ml#L6-L15)

Bonsai の `src/dune` は `preprocess (pps ppx_jane ppx_pattern_bind ppx_bonsai …)` を宣言している。
`graph_info.ml` の型には `[@@deriving sexp, bin_io, compare]` や `stable_record` も付くため、このソースには複数の生成が関わる。
同じ `src/dune` のライブラリ節には `inline_tests` が無い。
したがって、このファイルは拡張の組み合わせを確認する事例として使い、固定版の上流ランナーがこのファイルの試験を列挙することは別途調べる。 [Bonsai の src/dune](https://github.com/janestreet/bonsai/blob/3a02b5736fcb4aace7a973bec0ad17dc046afdfe/src/dune#L1-L9)

Dune は `(pps …)` を前処理として実行し、`inline_tests` のバックエンドからランナーの生成と実行を組み立てる。
`ppx_expect` のランナーは、試験中の出力を元の期待値と比較し、不一致を元のソース位置に対応する差分として示す。
前処理の成功と試験の成功は異なる段階であり、展開したソースとランナーの両方が要る。 [Dune の前処理](https://dune.readthedocs.io/en/stable/reference/preprocessing-spec.html#using-ppx-rewriters) · [Dune の試験](https://dune.readthedocs.io/en/stable/tests.html) · [ppx_expect の仕様](https://github.com/janestreet/ppx_expect#readme)

## 実装すること

まず `ppx_expect` と対応するインライン試験バックエンドの版を固定し、小さなライブラリを展開する。
[ADR 0358](0358-build-upstream-test-dependency-graphs.md) の生成ノードに、元ソース、PPX の版と順序、引数、ドライバーの版、生成時の依存、ランナー実行時の依存を記録する。
元ソースの `.ml` と `.mli` と生成ソースを対応づける。
PPX が追加するランタイムと、バックエンドが生成するランナーも、明示したノードとして依存グラフに入れる。
指定した PPX の組み合わせが無い場合や、生成後のソースを mimoid が読めない場合は、その段階の診断を記録する。

展開前に、上流のテスト定義または展開とは独立した参照発見から、対象の試験 ID と期待チェックポイントを確定する。
各登録済み試験を、パッケージの固定版、対象、リポジトリ相対パス、元の開始位置の組で識別する。
名前のない試験にも開始位置があるため、同じ名前や名前のない複数の試験を数え分けられる。
チェックポイントは、試験 ID と元の `[%expect]` の開始位置の組で識別する。
基準実行と mimoid 経路のそれぞれについて、登録した試験、実行した試験、到達したチェックポイントを、この事前集合と照合する。
両経路で同じ試験や必須チェックポイントが欠けた場合も、スイートは未達とする。
ランナーで出力を比較し、成功件数と失敗件数を元の試験 ID に対応づける。
不一致の差分と診断に元ソースの位置を付け、補正した期待値を元ソースに自動で書き戻さない。

前処理とランナー生成には、[ADR 0358](0358-build-upstream-test-dependency-graphs.md) が定める実行の許可、隔離、成果物の来歴の記録を使う。
ホストの OCaml ツールチェーンは PPX ドライバーとランナーソースを用意するために使える。
試験対象のモジュールとランナーの実行ファイルは、展開後の OCaml ソースを mimoid に渡して作る。
ホストの OCaml で作った参照用実行ファイルは、期待値や結果を照合するために別に扱う。

Bonsai の事例では、`ppx_expect` と生成ランナーの fixture が通った後で、固定版の Dune 定義から生成依存を調べる。
`[%bin_digest]` と他の deriving が必要とする生成物を別々に記録し、実測で確かめた組み合わせだけを追加する。
`ppx_expect` だけで Bonsai の対象モジュールとその依存を展開できるかの判断は、固定版のドライバーによる生成結果と新たな診断に基づく。

## 実装しないこと

未展開の OCaml ソースに対する [ADR 0114](0114-ocaml-stdlib-100-percent-compilation.md) の拒否規則は維持する。
採択時は、許可した前処理をフロントエンドの外で実行する範囲を、同提案の「実装しないこと」への補足としてステータスに記録する。
任意の PPX プラグインの自動実行、利用する PPX が無い場合の拡張の消去、ホストコンパイラによる試験対象の代替は対象外とする。
Bonsai 全体の試験成功は、この提案の受けいれ条件に含めない。

## 不変条件

- I1: 必要な PPX と生成依存の固定版が計画に揃わない場合、未展開の拡張がある試験を成功として記録しない。
- I2: 両経路の登録集合と実行集合および到達したチェックポイントの集合が、元のテスト定義または独立した参照発見で確定した対象と一致するときに限り、全件実行として扱う。
- I3: 到達した各チェックポイントの出力を元の期待値と比較し、不一致を失敗と差分で報告する。
- I4: 上流試験の成果物として数える実行ファイルは、展開後の対象ソースとランナーソースを mimoid でコンパイルしたものに限る。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `ppx_expect` が未登録のソース | 生成依存の不足を記録し、成功件数に含めない | I1 |
| 同じ名前または無名の試験が2件 | 元の位置に対応する2件の結果を保持する | I2 |
| 一つの試験に空出力と文字列出力の二つの期待値 | 各チェックポイントの出力を個別に比較する | I3 |
| 両経路が同じ一件の試験、または同じ一箇所の必須チェックポイントを落とす | 事前に確定した集合との差を報告し、スイートを未達とする | I2 |
| 期待値との不一致が1件 | 元のソース位置と差分を出し、失敗を数える | I2, I3 |
| 生成後の必須ランタイムが見つからない | 依存の診断を返す | I1, I4 |
| ホストコンパイラで作った参照用のランナーだけがある | 参照結果としてのみ記録する | I4 |

## 受けいれ条件

- A1: 固定した `ppx_expect` と対応ランナーで、小さな fixture の同一のソースを Dune と mimoid 経路でそれぞれ実行する。元ソースから独立に拾った試験 ID と期待チェックポイントを基準に、登録、実行、到達の集合と、結果、差分、元の位置を照合する。両経路から同じ一件の記録を除いた入力では、照合が未達になることを確かめる。
- A2: PPX またはランタイムを一つ外して再試行すると、生成またはリンクの依存不足を記録し、試験の成功件数は 0 になる。
- A3: 固定版 Bonsai の `graph_info.ml` について、Dune の PPX 定義と、`let%expect_test`、`[%expect]`、`[%bin_digest]` に必要な生成ノードを記録する。固定版の生成物が揃った環境で mimoid を実行し、到達した段階、診断、生成物の有無を報告する。

## テスト設計

`adr0367_i1_i2_i3_i4_*` は、境界表の各入力を個別の fixture として検査する。
`adr0367_a1_*` の fixture には、同名の試験、無名の試験、意図した出力不一致を含める。
Dune と mimoid の両方で意図した不一致を確かめ、その試験を上流試験の通過数には含めない。
Dune と mimoid の出力に実行環境固有の一時パスがある場合はリポジトリ相対パスに戻して照合する。
`adr0367_a2_*` は依存の欠落と結果を照合する。
`adr0367_a3_*` は固定版の生成物を利用できる環境で実施し、[ADR 0357](0357-run-pinned-popular-library-test-suites.md) の診断記録に残す。

## トレードオフ

上流の PPX とランナーを使うと、期待値の比較と試験の登録の規則を再利用できる。
その代わり、展開コードの依存とツールチェーンの版を入力として固定する必要がある。
小さい fixture から始めると、生成処理が動いたことと、特定のアプリケーションの全試験が動くことを別々に確かめられる。

## 参考文献

- [Dune — Preprocessing Specification](https://dune.readthedocs.io/en/stable/reference/preprocessing-spec.html)
- [Dune — Writing and Running Tests](https://dune.readthedocs.io/en/stable/tests.html)
- [janestreet/ppx_expect](https://github.com/janestreet/ppx_expect)
