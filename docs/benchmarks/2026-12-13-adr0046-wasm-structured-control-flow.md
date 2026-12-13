# [ADR 0046](../adr/0046-wasm-structured-simple-control-flow.md) の実装版の計測

## 概要

[ADR 0046](../adr/0046-wasm-structured-simple-control-flow.md) の実装で、`workloads` の Wasm の `sum_loop` は 9.916 ms から 2.535 ms、`licm_loop` は 13.218 ms から 2.420 ms に短縮した。
`workloads` の mSSA は 462 操作で一致し、Wasm の関数本体の合計は 9,655 B から 8,835 B に減った。
同じ入力の AArch64 オブジェクトはバイト一致した。

## 測定経路と条件

```mermaid
flowchart LR
  input["同じ入力、release ビルド"] --> before["変更前 470fa76"]
  input --> after["実装 c7d8855"]
  before --> check["戻り値、IR、サイズ、時間"]
  after --> check
```

同じ arm64 macOS 27.0 上の Rust 1.100.0 で、`CARGO_INCREMENTAL=0 cargo build --release --locked --offline` を実行した。
`sh benchmarks/mssa-cfg/measure.sh "$before" "$after" "$new_results"` で、コンパイルを 31 ペア、実行を 21 ペア測定した。
Wasm の実行エンジンは Node.js 26.13.1。
結果の読み方と再現手順は [既存の計測手順](../research/mssa-cfg-compaction.md#実装前後の計測を再現する) を参照。

## 結果

| 対象 | ペア数 | 変更前の中央値 | 実装の中央値 | ペア差の中央値 [第 1–第 3 四分位] |
| --- | ---: | ---: | ---: | ---: |
| `sum_loop` の Wasm 実行、ms/呼び出し | 21 | 9.916 | 2.535 | -7.362 [-7.507, -7.280] |
| `licm_loop` の Wasm 実行、ms/呼び出し | 21 | 13.218 | 2.420 | -10.797 [-10.933, -10.690] |
| `workloads` の Wasm コンパイル、µs | 31 | 1,657 | 1,670 | +17 [-44, +98] |
| `workloads` の Wasm コード生成、µs | 31 | 132 | 131 | +2 [-6.5, +5] |

`workloads` の Wasm は [以前の試作](2026-12-13-llvm-optimization-trials.md) の出力とバイト一致した。
`choose`、`choose512`、`cyclic_ones` の Wasm にはバイト差がなかった。
WASI Preview 1 と Preview 2 では、Wasmtime 50.0.1 で `showcase` の出力が変更前後とも `89` だった。
実行時間の差は測定した入力と実行環境に限られる。
`workloads` のコンパイル時間のペア差の四分位範囲には 0 が含まれる。

生ログと出力は [計測アーカイブ](2026-12-13-adr0046-wasm-structured-control-flow/evidence.tar.gz) の `bench/raw/`、集計は `bench/summary.txt`、WASI の試行結果は `wasi/` に収録した。
