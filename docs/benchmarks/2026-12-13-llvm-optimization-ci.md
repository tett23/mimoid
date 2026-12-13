# LLVM 由来の最適化候補の CI 計測と採否

## 概要

GitHub Actions の macOS ランナーで 9 件を単独で評価した。
採択する候補は作業リスト DCE の 1 件である。
長さ 2,048 のデッドチェーンで、削除パス単体の時間は 46.087 ms から 0.093 ms に短縮した。
残る 8 件は、既存ワークロードでの利得が小さいか再現しなかったため破棄する。

## 測定経路

```mermaid
flowchart LR
  input["同じ入力と同じ CI ランナー"] --> baseline["基準 release"]
  input --> trial["候補を 1 件だけ有効にした release"]
  baseline --> pair["実行順を交互にした比較"]
  trial --> pair
  pair --> logs["戻り値、IR、生成物サイズ、時間の生ログ"]
```

## 環境と方法

基準は `85d2d9f1f59e75591c687331e533a26f840fe5f9` とした。
GitHub Actions の `macos-15` arm64、Rust 1.100.0、Node.js 26.15.0 で実行した。
候補ごとに同じジョブ内で基準と候補を交互に実行し、初期実行を計測から外した。
基準と候補の時間差は、同じペア内で「候補 − 基準」として求めた。

標準入力の `choose`、`workloads`、`choose512` はコンパイルを 31 ペア測った。
`choose`、`workloads`、`cyclic_ones` は実行を 21 ペア測り、Wasm と AArch64 の戻り値が一致することを確認した。
`showcase` は Wasm と AArch64 のコンパイルを 21 ペア測り、両出力の `main` の結果が 89 になることを確認した。
各候補の合成入力でも構造と意味を確認した。
DCE パス単体の比較は 12 ペアで、長いデッドチェーンを削除して生存命令を保持した。

[初回 CI](https://github.com/tett23/mimoid/actions/runs/49123002898) で 9 件を測った。
支配木 CSE は入口テーブルの複製削減まで実装した版を [追加 CI](https://github.com/tett23/mimoid/actions/runs/49123440716) で再計測した。
作業リスト DCE は試験スイッチを除いた正式実装版も [追加 CI](https://github.com/tett23/mimoid/actions/runs/49123545096) で比較した。
SCCP の CI 出力ディレクトリ名 `0037` は試作時の番号で、正式な ADR 番号は 0047 とした。

## 結果

| 候補 | 合成入力または実入力で確認した効果 | `workloads` の Wasm コンパイル時間のペア差中央値 [第 1–第 3 四分位]、µs | 判断 |
| --- | --- | ---: | --- |
| [ADR 0038](../adr/0038-mssa-dominator-scoped-cse.md) 支配木 CSE | 合成例の加算 4→2。標準入力の出力はバイト一致。入口テーブルの複製削減も入れた比較では `choose512` の時間差に 0 を含む | +21 [-39, +73] | 破棄 |
| [ADR 0039](../adr/0039-mssa-fixed-width-integer-identities.md) 固定幅整数の局所簡約 | 合成例で XOR 1→0。標準入力はバイト一致。`choose512` のコンパイルはペア差 +248 [13, 557] µs | +10 [-32, +39] | 破棄 |
| [ADR 0040](../adr/0040-mssa-compose-forwarding-edges.md) 中継辺の引数合成 | 合成モジュールで 13→12 ブロック、2,601→2,522 B。標準入力はバイト一致 | +7 [-36, +41.5] | 破棄 |
| [ADR 0041](../adr/0041-mssa-sink-common-scalar-tails.md) 共通スカラー末尾 | 合成例の加算 2→1。合成モジュールの Wasm は 2,601→2,594 B。標準入力はバイト一致 | +24 [-66.5, +91] | 破棄 |
| [ADR 0042](../adr/0042-mssa-jump-threading-without-cloning.md) ジャンプスレッディング | 合成例 64.596→61.241 ns/回、21 ペア。標準入力はバイト一致 | +28 [+5.5, +64] | 破棄 |
| [ADR 0043](../adr/0043-mssa-dead-control-elimination.md) デッド制御除去 | 合成モジュールで 13→10 ブロック。標準入力はバイト一致 | +42 [-83, +79.5] | 破棄 |
| [ADR 0044](../adr/0044-mssa-worklist-dead-instruction-elimination.md) 作業リスト DCE | 2,048 命令のデッドチェーンでパス単体が 46.087→0.093 ms。標準入力の生成物はバイト一致 | -10 [-44.5, +42.5] | 採択 |
| [ADR 0045](../adr/0045-native-fallthrough-block-placement.md) AArch64 の配置 | `workloads` の分岐 455→446、`.text` 10,340→10,304 B。AArch64 の `sum_loop` と `licm_loop` の実行差の四分位範囲は 0 を含む | 対象は AArch64 | 破棄 |
| [ADR 0047](../adr/0047-mssa-sparse-conditional-constant-propagation.md) SCCP | 合成例 24→22 ブロック。実入力 `showcase` は 50→48 操作、Wasm 2,671→2,660 B。標準入力はバイト一致 | +67 [+25, +229.5] | 破棄 |

作業リスト DCE ではパス単体のペア差中央値が -45.985 ms、四分位範囲が [-47.289, -44.506] ms だった。
この数値はコンパイル全体の短縮を表さない。
採択理由は、長いデッドチェーンで反復走査を避け、出力を維持できたことである。
正式実装版の `workloads` の Wasm コンパイル中央値は基準と同じ 1,532 µs で、差の四分位範囲は 0 を含んだ。正式実装版と基準の標準 4 入力・2 ターゲットの成果物はすべてバイト一致した。

## 再現と限界

[生ログと計測スクリプト](2026-12-13-llvm-optimization-ci/evidence.tar.gz) は、各実行の成果物と、その実行で用いたワークフロー・パッチを収録する。
各 `summary.txt` は `raw/` のプロファイルと出力から、基準リポジトリの `benchmarks/mssa-cfg/summarize.js` で再集計できる。
`showcase.jsonl` は各ペアの IR、生成物のサイズ、コンパイル時間を含む。
`focused-tests.log` の `sample` 行は DCE の各ペアのナノ秒である。

判断は測定した入力とランナーに限る。
AArch64 の配置試作では機械語のメモリ命令数を取得したが、値ごとのスピル数を直接計測していない。
破棄した変換は、合成入力で意味を保存できなかったという判定ではなく、既存入力での効果が導入を支持しなかったという判定である。

## 参考文献

- [LLVM の mSSA 最適化調査](../research/llvm-mssa-optimization-source-survey.md)
- [先行するローカル試作計測](2026-12-13-llvm-optimization-trials.md)
