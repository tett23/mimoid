# LLVM 由来の最適化 10 件の試作計測

## 概要

mimoid の [LLVM 最適化調査](../research/llvm-mssa-optimization-source-survey.md) の候補 10 件を、`933e224e2b86dfc22c317fc851aeee966d888d0c` に対する独立に切り替え可能な試作で評価した。
Wasm の直接構造化では、既存ワークロードの `sum_loop` が 19.65 ms から 4.61 ms、`licm_loop` が 24.85 ms から 4.42 ms に短縮した。
作業リスト DCE は長いデッドチェーンを削除するパス単体で 61.388 ms から 0.125 ms に短縮した。
SCCP は既存の Emet デモで mSSA を 2 命令、Wasm を 11 B 削減した。
ADR 0037〜0046 は提案状態であり、試作パッチはコミットしていない。

## 測定経路

```mermaid
flowchart LR
  Input["同じ入力"] --> Base["固定した基準ビルド"]
  Input --> Trial["候補を1件だけ有効にした試作"]
  Base --> Check["結果・ホスト呼び出し列を照合"]
  Trial --> Check
  Check --> Profile["IR・出力サイズ・時間を比較"]
```

## 環境と方法

arm64 の macOS 27.0、Rust 1.100.0、Node.js 26.13.1 を使った。
Wasm は Node.js で、AArch64 オブジェクトはシステム C コンパイラでリンクして実行した。
Wasm の逆アセンブルは LLVM 21.1.8 の `llvm-objdump` で確認した。
コンパイラは `CARGO_INCREMENTAL=0 cargo build --release --locked --offline` で作成した。

既存の `benchmarks/mssa-cfg/measure.sh` は、`choose`、`choose512`、`workloads`、`cyclic_ones` を対象に使った。
mSSA の試作は全候補でクイック比較を行い、2 ペアとバイト比較で変換有無の影響を確認した。
別に、`examples/showcase.emet` を `emet-parse` で変換して各候補の Wasm と AArch64 を確認し、2 回のウォームアップ後にコンパイルを 21 ペアで比較した。
ベースライン同士でもコンパイル時間には差が出た。
ビルドや他の試行も並行していたため、今回の全コンパイル時間の差は採択の根拠に使わない。

バックエンドでは同じ試作バイナリから Wasm と AArch64 を別々に出力した。
Wasm には直接構造化だけ、AArch64 には配置だけが効く。
標準モードでコンパイルを 31 ペア、実行を 21 ペア測った。
`sum_loop` と `licm_loop` は 500 万反復の呼び出しを 5 回実行し、その平均を各試行の時間とした。
別の Node.js プロセス内では、基準と候補の両方をロードし、30 万反復を 5 回ずつ実行して 31 ペア比較した。

## 結果

| ADR | 変換を狙った入力での結果 | 既存入力での効果 | 試作の評価 |
| --- | --- | --- | --- |
| 0037 SCCP | 合成例全体で 24→22 ブロック、77→67 IR 操作、Wasm 3,110→3,022 B | `showcase` は 50→48 IR 操作、Wasm 2,820→2,809 B、AArch64 3,823→3,815 B | 実入力で削減が確認できた。コンパイル費用と発生頻度をさらに確認する価値がある |
| 0038 支配木 CSE | 加算 4→2 個、合成例の Wasm 2,646→2,632 B | 照合した既存入力はバイト一致 | 狙った重複を除去できた。今回の追加パスは既存 CSE の表複製を置換していない |
| 0039 固定幅整数の局所簡約 | `xor` 1→0 個、合成例の Wasm 2,646→2,643 B | 照合した既存入力はバイト一致 | 局所規則として成立した。試した入力での発生頻度は低い |
| 0040 中継辺の引数合成 | 対象関数 5→4 ブロック、4→3 分岐、合成例の Wasm 2,706→2,680 B | 照合した既存入力はバイト一致 | 引数の入れ替えを伴う分岐を除去できた。実入力での利得は未確認 |
| 0041 共通スカラー末尾 | 対象関数の加算 2→1 個、合成例の Wasm 2,706→2,699 B、AArch64 3,650→3,658 B | 照合した既存入力はバイト一致 | IR の縮小だけで判断できない。バックエンドごとの採算判定が必要 |
| 0042 ジャンプスレッディング | 合成例全体で 77→76 IR 操作、Wasm 3,110→3,098 B | 照合した既存入力はバイト一致 | 命令を複製せず、確定した経路だけを短絡できた。実入力での利得は未確認 |
| 0043 デッド制御除去 | 対象関数 4→1 ブロック、3→0 分岐、合成例の Wasm 2,706→2,614 B | 照合した既存入力はバイト一致 | 単純なダイヤ形で成立した。複数の合流点を含む制御には適用していない |
| 0044 作業リスト DCE | 2,048 個のデッド命令のチェーンを同じ削除集合で処理し、パス単体 61.388→0.125 ms | 照合した既存入力はバイト一致 | 長い依存チェーンで有効。全コンパイル時間への寄与は未確定 |
| 0045 AArch64 fall-through | `workloads` の機械語分岐 455→446 個、`.text` 10,340→10,304 B。メモリ命令は 815 個で一致 | `showcase` と `cyclic_ones` の出力はバイト一致 | サイズには効果がある。確認したネイティブ実行時間の改善は判別できない |
| 0046 Wasm の直接構造化 | `workloads` の `br_table` 28→9 個、関数本体計 9,655→8,835 B | `showcase` は 2,820→2,671 B。既存の 2 ループで実行時間を短縮 | 試した中で実ワークロードへの効果が最も大きい。境界と golden を整理した上での採択候補 |

`showcase` の戻り値 `89` は基準と全候補の試行で一致した。
mSSA 試作の合成入力では、戻り値、ホスト呼び出しの順序とインポートを照合した。
SCCP とジャンプスレッディングはそれぞれ 155 テストが通過した。
バックエンドの全体テストは 150 件が通過した。
初回の試作では、`mixed_effect` の Wasm が 4,915 B から 4,735 B に変わり、既存のハッシュと一致しなかった。
Wasm 構造化だけを有効にして全 5 試料の golden を再生成したところ、`mixed_effect`、`workloads_1x`、`workloads_50x` の 3 件で Wasm のバイト数と SHA-256 が変わった。
この 3 件だけを試作パッチ内で更新すると、全 151 テストが通過した。
mCore、mSSA、ABI、AArch64、x86_64、最適化統計の golden もすべて一致した。
新旧ハッシュとテスト結果は `wasm-golden-regenerate.log` と `wasm-golden-updated-tests.log` に収録した。
バックエンド試作で `--no-opt` 相当、`Aggregated`、`Exact` の mSSA と成果物を照合した 12 ファイルはバイト一致した。

| 指標 | ペア数 | 基準の中央値 | 試作の中央値 | ペア差の中央値 [第 1–第 3 四分位] | 生ログ |
| --- | ---: | ---: | ---: | ---: | --- |
| Wasm `sum_loop`、ms/呼び出し | 21 | 19.654 | 4.612 | -13.890 [-17.597, -12.878] | `backend-full/raw/run.workloads.wasm.*` |
| Wasm `licm_loop`、ms/呼び出し | 21 | 24.848 | 4.421 | -20.136 [-25.306, -18.212] | `backend-full/raw/run.workloads.wasm.*` |
| AArch64 `sum_loop`、ms/呼び出し | 21 | 5.501 | 5.659 | +0.026 [-0.156, +0.437] | `backend-full/raw/run.workloads.obj.*` |
| AArch64 `licm_loop`、ms/呼び出し | 21 | 5.846 | 5.898 | +0.081 [-0.270, +0.461] | `backend-full/raw/run.workloads.obj.*` |
| Wasm `sum_loop`、同一 Node.js プロセス、ms/呼び出し | 31 | 1.093 | 0.236 | -0.843 [-1.048, -0.677] | `backend/paired-wasm.json` |
| Wasm `licm_loop`、同一 Node.js プロセス、ms/呼び出し | 31 | 1.416 | 0.223 | -1.079 [-1.369, -0.992] | `backend/paired-wasm.json` |
| 作業リスト DCE、長さ 2,048、パス単体 ms | 12 | 61.388 | 0.125 | 生ログに各ペアを記録 | `scalar/dce-paired.log` |

## 詳細と再現

生ログ、合成入力と試作パッチを [計測アーカイブ](2026-12-13-llvm-optimization-trials/evidence.tar.gz) に収録した。
アーカイブ内の `TRIALS-README.md` に基準コミットとパッチごとの試験スイッチを記載した。
4 本のパッチは同じ基準の別々の checkout に対して `git apply --check` を通過した。
各パッチに含まれる変換は個別の計測用で、異なるパッチを統合したビルドは検証していない。

バックエンドの実測は、未変更と試作の release バイナリを既存の計測スクリプトに渡して再現できる。
後続の Node.js コマンドは、同じ計測から出力された 2 ファイルを 1 プロセスで比較する。

```sh
sh benchmarks/mssa-cfg/measure.sh "$base_bin" "$trial_bin" "$new_run_dir"
node "$bundle/backend/paired-wasm.mjs" \
    "$new_run_dir/raw/before.workloads.wasm" "$new_run_dir/raw/after.workloads.wasm"
```

DCE のパス単体の比較には、スカラー用パッチを当てた checkout で次を使う。

```sh
cargo test --release --locked --offline --lib \
    adr0044_a2_paired_dead_chain -- --ignored --nocapture
```

## 限界

Wasm の速度差は Node.js の実行結果であり、他の実行環境や複雑な CFG にそのまま当てはまるかは未確認である。
作業リスト DCE は合成した長いデッドチェーンで効果が大きく、既存ワークロードで同じ改善を示してはいない。
AArch64 の配置試作は、分岐数とメモリ命令数を照合した。
値ごとのスピル数を直接計測していない。
mSSA の複数パスを組み合わせた場合の相順序と性能は未計測である。

## 参考文献

- [LLVM の mSSA 最適化調査](../research/llvm-mssa-optimization-source-survey.md)
- [ADR 0034](../adr/0034-mssa-cfg-compaction.md)
- [既存の CFG 圧縮の計測記録](2026-12-13-mssa-cfg-compaction.md)
