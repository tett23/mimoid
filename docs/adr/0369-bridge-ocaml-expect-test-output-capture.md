# ADR 0369: OCaml の expect 試験から出力捕捉を呼び出す

Status: accepted-pending {"depends":["docs/adr/0367-expand-pinned-ocaml-ppx-for-inline-tests.md"]}

## 文脈

[ADR 0367](0367-expand-pinned-ocaml-ppx-for-inline-tests.md) は、PPX が生成した試験とランナーを mimoid でコンパイルし、元の試験 ID と期待箇所を照合する。
固定版のランナーが試験の出力を読むためには、実行時に標準出力と標準エラーを一時的に同じ捕捉先へ向ける必要がある。
本 ADR は、その捕捉と復元を mimoid の OCaml フロントエンドおよびネイティブランタイムから呼ぶ契約を決める。

## 調査した事項

固定候補の `ppx_expect` v0.17.3 は、`ppx_expect.runtime` と `ppx_expect.config` を展開後の依存に加える。
インライン試験のバックエンドは `ppx_expect.evaluator` をランナーに加え、`ppx_inline_test` を継承する。
固定候補の `ppx_inline_test` v0.17.1 は、試験を起動する `Ppx_inline_test_lib.exit ()` のソースを生成する。 [ppx_expect の src/dune](https://github.com/janestreet/ppx_expect/blob/49b86d5ac2e11602b2464b9970e569f32c877d9b/src/dune#L1-L12) · [ppx_inline_test の src/dune](https://github.com/janestreet/ppx_inline_test/blob/b0cfd25c40c23014465a37680579850fd425e35d/src/dune#L12-L19)

固定版の `runtime/test_block.ml` は捕捉用一時ファイルを書き込みと読み込みの両方で開き、標準出力と標準エラーの向き先を変える。
チェックポイントでは出力を flush し、位置を取得する。
付属 C スタブは OCaml の `Channel` レイアウトから記述子を取り出し、`dup`、`dup2`、`lseek` と `fflush` を使う。
一方、現在の mimoid では OCaml チャネルを記述子として表し、`put_to` は記述子 2 の出力を標準エラーへ、ほかを標準出力へ送る。
`caml_ml_flush` は `()` を返す。 [試験ブロック](https://github.com/janestreet/ppx_expect/blob/49b86d5ac2e11602b2464b9970e569f32c877d9b/runtime/test_block.ml#L25-L89) · [捕捉の C スタブ](https://github.com/janestreet/ppx_expect/blob/49b86d5ac2e11602b2464b9970e569f32c877d9b/runtime/ppx_expect_runtime_stubs.c#L54-L113) · [mimoid の記述子出力](https://github.com/tett23/mimoid/blob/47ee88c0ecd7d2e3a1ab8fac876babd18e00258c/languages/ocaml/src/externs.rs#L1586-L1595) · [mimoid の flush](https://github.com/tett23/mimoid/blob/47ee88c0ecd7d2e3a1ab8fac876babd18e00258c/languages/ocaml/src/externs.rs#L1881-L1900)

`ppx_inline_test.runner.lib` の C スタブも OCaml ABI の `Val_true` を返す。
これらの C スタブの引数や返り値は、現在の mimoid の表現ではそのまま受け渡せない。
この調査は固定版ソースと現行コードの照合である。
固定ドライバーを使った生成とランナーの実行は未確認である。 [am_testing.c](https://github.com/janestreet/ppx_inline_test/blob/b0cfd25c40c23014465a37680579850fd425e35d/runner/lib/am_testing.c#L1-L3)

## 実装すること

最初の対象を、単一プロセスで逐次実行するネイティブ OCaml の expect 試験とする。
固定した試験ランナーの OCaml ソースは mimoid でコンパイルし、捕捉に必要な外部宣言だけを mimoid のランタイム操作へ対応づける。
[ADR 0358](0358-build-upstream-test-dependency-graphs.md) の依存グラフには、固定版ランナーの外部宣言と、対応するターゲットの操作の組を記録する。
同名の宣言でも、版、宣言の型、引数の個数が対応表に一致しなければ、その実行を未対応として止める。

| 固定版ランナーの外部宣言 | mimoid 側の契約 |
| --- | --- |
| `ppx_expect_runtime_before_test` | 記述子 1 と 2 を保存し、両方をランナーの一時出力先へ向ける |
| `ppx_expect_runtime_after_test` | 保存した二つの記述子を復元し、捕捉用に確保した保存記述子を閉じる |
| `ppx_expect_runtime_out_channel_position` | 捕捉先に書き込まれたバイト単位の現在位置を返す |
| `ppx_expect_runtime_flush_stubs_streams` | 捕捉対象のストリームを flush し、その失敗を返す |
| `Base_am_testing` | 当該インライン試験のランナーであることを mimoid の真偽値として返す |

記述子を開く処理とファイルの読み戻しには、隔離された試行ディレクトリの中だけを使う。
チェックポイントの範囲は、前回までに読んだ位置から、今回 flush した後の位置までとする。
捕捉前に既存のバッファを flush し、捕捉を終える前に試験の出力を flush する。
試験の例外や捕捉途中の失敗でも、確保済みの記述子を閉じ、変更済みの標準記述子を復元する。
復元できないときは、同じプロセスで次の試験を起動しない。

試験結果の TSV は、捕捉中の試験出力と別の経路で保全する。
捕捉したバイトの比較と期待値の正規化には固定版ランナーの規則を使う。
既存の [ADR 0367](0367-expand-pinned-ocaml-ppx-for-inline-tests.md) の事前選択・到達の照合を通し、結果の一部が未取得の試験を成功にしない。
捕捉機能が使えないターゲットでは、起動前にその段階の診断を返す。

## 実装しないこと

OCaml の汎用 C ABI、任意の外部宣言の置換、Wasm への移植、同時に複数の試験が標準記述子を変更する実行は対象外とする。
Bonsai の `[%bin_digest]` は別の生成ノードであり、このランタイムに含めない。
対象コードや OCaml ランナーソースを、参照 OCaml のコンパイル済み成果物で代用する方法は対象外とする。

## 不変条件

- I1: 捕捉の開始と終了で元の標準記述子を保ち、途中で失敗したときも復元または次の試験の停止に至る。
- I2: 各チェックポイントが取得するバイト列は、前のチェックポイントの直後から今回の flush 後の位置までである。
- I3: 固定ランナーと ABI の対応が揃わない試行を、成功として記録しない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 出力が空の二つの連続チェックポイント | 両方とも空バイト列 | I2 |
| 標準出力と標準エラーへ順に書き、二つの箇所で捕捉 | 書き込み順と各捕捉範囲を保つ | I2 |
| 片方の標準記述子を置き換えた後でエラー | 変更済みの記述子を復元し、保存記述子を閉じる | I1 |
| 捕捉中の試験が例外を送出 | 結果を失敗とし、次の試験の捕捉には混ぜない | I1, I3 |
| ランナーの版が異なるか、対象操作が無い | 起動前の診断を記録する | I3 |

## 受けいれ条件

- A1: 固定版 PPX の小さい fixture を、参照 Dune 経路と mimoid のネイティブ経路でそれぞれ実行する。複数チェックポイントで捕捉した標準出力と標準エラーの内容、元の位置、件数が一致する。
- A2: 捕捉の途中で失敗する fixture と、続けて起動する正常な試験を用意する。元の記述子の復元、成功・失敗の記録と、別の試験へ出力が混ざらないことを確かめる。
- A3: 一つの操作が無いか固定版が異なるとき、展開が成功していても試験は起動せず、依存または ABI の段階を出力する。

## テスト設計

`root_adr0369_i1_a2_restores_descriptors_on_error` では、記述子の置換途中と試験本体の両方に失敗を入れる。
`root_adr0369_i2_a1_captures_between_checkpoints` では、空の区間と標準出力・標準エラーを含む区間を固定版の両経路で比較する。
`root_adr0369_i3_a3_requires_pinned_runtime_operations` では、固定版と対応の不一致をそれぞれ検査する。

## トレードオフ

チャネルの内部表現を共有せずに捕捉操作を対応づけると、固定ランナーの OCaml 部分に同じ期待値比較を使える。
一方、版ごとの外部宣言と挙動を記録して検証する費用がかかる。
最初の対象を逐次のネイティブ実行に絞ると、プロセス全体の記述子を変える実装の境界を確認できる。

## 参考文献

- [ppx_expect v0.17.3 の固定ソース](https://github.com/janestreet/ppx_expect/tree/49b86d5ac2e11602b2464b9970e569f32c877d9b)
- [ppx_inline_test v0.17.1 の固定ソース](https://github.com/janestreet/ppx_inline_test/tree/b0cfd25c40c23014465a37680579850fd425e35d)
