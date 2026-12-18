# Emet パーサー速度・ヒープ残留および全言語テスト計測（2026-12-18）

## 概要

[ADR 0124](../adr/0124-haskell-inline-pragma-and-strict-let.md)〜[ADR 0130](../adr/0130-force-unboxed-tuple-sum-scrutinees.md)（および `libpeghs 7b924e0` 更新の [ADR 0123](../adr/0123-update-peg-hs-head-7b924e0.md)）をすべて `main`（`fb04a00`）へ統合した状態で、全言語コンパイラのビルド・テスト通過、標準ベンチマーク、および `Emet` パーサーの実行速度・最大 RSS・ヒープ残留量を実測した。

結果として、全 8 言語クレート（`common`・`haskell`・`scala3`・`ocaml`・`fsharp`・`koka`・`idris2`・`emet`）のリリースビルドおよびテストはすべて失敗 0・無視 0 で通過した。`Emet` パーサーの `peghs_parse_cbor_cst` 実行速度は、4 KB 入力で中央値 **5,489.47 ms → 1,809.31 ms（3.03 倍高速化）**、20 KB 入力で中央値 **25,327.47 ms → 8,416.62 ms（3.01 倍高速化、単一 `ByteString` 返却ラッパでは 6,274.48 ms・4.04 倍）** へ改善した。また、4 KB 入力の最大 RSS は 3 回実行で **1.48 GiB → 6 回実行で 697.4 MiB（2.17 分の 1）** に削減され、1 回あたりのヒープ残留は 1.55 GB 級から **28.5 MiB（4 KB 時）** および **31.6 KiB（20 KB 時）** まで縮小した。

## 測定経路と構成

```mermaid
flowchart LR
  Hpeg["grammar/Emet.hpeg"] -->|"peg-hs gen (7b924e0)"| Gen["Gen.hs (Emet.Grammar)"]
  Gen --> Entry["PegHsEntry.hs + peg-runtime (Direct.hs 除外)"]
  Entry -->|"mimoid-hs --emit staticlib (fb04a00)"| Lib["libpeghs_mimoid.a"]
  Lib -->|"clang -O2 + 64 MiB pthread"| Bench["bench / bench_bytes"]
  Bench -->|"clock_gettime + __mimoid_heap_in_use"| Metrics["時間・残留・RSS 記録"]
```

## 環境と再現条件

- `mimoid`: `fb04a00`（`ADR 0123`〜`0130` 統合後 `main`、`mimoid-hs` リリースビルド）
- `peg-hs`: `7b924e0cf395b12bd7a2484c07a510199daa4201`（`peg-hs` CLI は GHC 9.10.3 `dist-newstyle` ビルド済みバイナリ、`peg-runtime` は `Cbor/Direct.hs` を除く全モジュール）
- `emet` 入力: `grammar/Emet.hpeg`、`tests/fixtures/adr0063/sources/a275c32349f9fcf0.emet`（4,273 B、構文エラー無し）、`92b581dc8bb18a45.emet`（20,000 B、構文エラー有り）
- OS・ハードウェア: macOS（arm64）、Apple `clang -O2`、64 MiB スタックの `pthread`

## Emet パーサー速度・メモリ計測結果

ベースラインは `peg-hs` 側調査報告書 `2026-12-18-mimoid-parser-bottleneck.md`（`eb4a510` 時点、4 KB N=5 中央値・20 KB N=3 中央値）である。

| 入力 | 計測項目 | ベースライン (`eb4a510`) | 今回 (`fb04a00`) | 改善比 |
| --- | --- | ---: | ---: | ---: |
| 4 KB (`4,273 B`) | `peghs_parse_cbor_cst` 中央値 (ms) | 5,489.473 | **1,809.307** | **3.03x** |
| 4 KB (`4,273 B`) | `peghs_parse_cbor_bytes` 中央値 (ms) | — | **1,829.976** | **3.00x** |
| 4 KB (`4,273 B`) | 最大 RSS（`/usr/bin/time -l`） | 1,583,906,816 B (3 回) | **731,316,224 B** (6 回) | **2.17x 削減** |
| 4 KB (`4,273 B`) | 1 回あたりヒープ残留 (`__mimoid_heap_in_use`) | 約 1.55 GB / 回 | **29,862,544 B** (28.5 MiB) | **約 54x 削減** |
| 20 KB (`20,000 B`) | `peghs_parse_cbor_cst` 中央値 (ms) | 25,327.469 | **8,416.622** | **3.01x** |
| 20 KB (`20,000 B`) | `peghs_parse_cbor_bytes` 中央値 (ms) | — | **6,274.478** | **4.04x** |
| 20 KB (`20,000 B`) | 最大 RSS（`/usr/bin/time -l`） | — | **738,279,424 B** (4 回) | — |
| 20 KB (`20,000 B`) | 1 回あたりヒープ残留 (`__mimoid_heap_in_use`) | — | **32,400 B** (31.6 KiB) | — |
| 空入力 (`0 B`) | `peghs_parse_cbor_cst` (iter 1, ms) | — | **4.360** | — |
| 空入力 (`0 B`) | 1 回あたりヒープ残留 (`__mimoid_heap_in_use`) | — | **14,912 B** (14.6 KiB) | — |

4 KB 入力（`peghs_parse_cbor_cst`）の各反復実測値は `1,809.902`・`1,796.280`・`1,809.307`・`1,827.492`・`1,802.080` ms であり、ばらつきが小さく安定している。`mimoid-hs --emit staticlib` による `Emet` パーサーの静的ライブラリコンパイル時間は `66.32 s`（出力サイズ約 28 MB）であった。

## 標準ベンチマーク（`scripts/run-benchmarks.sh --quick`）

`ADR 0129` 統合後の `main`（`9eecb7d`）で `sh scripts/run-benchmarks.sh --quick` を実行した結果、すべてのマイクロベンチマークが `allocs=0` で通過した。

| ワークロード | ネイティブ時間 (ms) | `allocs` | 備考 |
| --- | ---: | ---: | --- |
| `licm_loop` | 0.0030 | 0 | 結果 `18350000` |
| `tree_fbip` | 0.0430 | 0 | 結果 `18432` |
| `non_tail` | 0.0020 | 0 | 結果 `100` |
| `lazy_unused` | 0.0000 | 0 | 結果 `1001` |
| `list_fbip` | 0.0200 | 0 | 結果 `505500` |
| `cyclic_ones` | 0.0010 | 0 | 結果 `100`（Wasm `4,953 B`, `0.0033 ms`） |

## 全言語ビルド・テスト検証

`ADR 0129` 統合後（`9eecb7d`）に `sh scripts/build-languages.sh` および全 8 言語クレートの `cargo test --offline --all-targets -- --test-threads=1` を実行し、全件通過を確認した（`./bin/skipped-tests-count` は `0`）。また、`ADR 0130` 統合後（`fb04a00`）の `languages/haskell` 単体でも 121 テスト全件通過を確認した。

## 残る課題

- **戻り値サンク強制と残存 28.5 MiB の内訳**: C 側ハーネスから `peghs_parse_cbor_cst` / `peghs_parse_cbor_bytes` を直接呼んだとき、戻り値自体が `TAG_THUNK`（`0x54484e4b`）として返る。また、`__mimoid_drop` 後も 4 KB 正常パース時に 1 回あたり約 `28.5 MiB`（20 KB 時は `31.6 KiB`、空入力時は `14.6 KiB`）が `__mimoid_heap_in_use()` に残留しているため、公開 FFI 戻り値の自動強制または `4 KB` 正常パース時のみ残留する約 `28.5 MiB` のオブジェクト種別特定が後続課題として残る。
- **GHC `-O2` との絶対差**: 4 KB 入力における GHC `-O2`（`92.82 ms`）との比較では約 19.5 倍（59.1 倍から改善）であり、さらなる高速化には `peg-hs` 側の `Direct.hs` 経路（`GHC.IO` 対応）およびランタイム多値返却が有効と見込まれる。

## 参考文献

- `peg-hs` 側ベースライン調査: `/Users/tett23/repositories/src/github.com/tett23/peg-hs/.worktrees/proposal-adrs/docs/research/2026-12-18-mimoid-parser-bottleneck.md`
- [ADR 0123](../adr/0123-update-peg-hs-head-7b924e0.md)、[ADR 0124](../adr/0124-haskell-inline-pragma-and-strict-let.md)、[ADR 0125](../adr/0125-unboxed-tuples-sums-and-state-token-elimination.md)、[ADR 0126](../adr/0126-haskell-text-literal-utf8-and-builder-bulk-copy.md)、[ADR 0127](../adr/0127-perceus-rc-borrowing-and-freelist-optimization.md)、[ADR 0128](../adr/0128-native-word32-array-and-bulk-copy-primops.md)、[ADR 0129](../adr/0129-reclaim-runst-and-closure-heap-in-mcor.md)、[ADR 0130](../adr/0130-force-unboxed-tuple-sum-scrutinees.md)
