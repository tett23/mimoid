# Benchmark Record: root [ADR 0143](../adr/0143-fix-strict-record-fields-and-dotted-ctor-lookup.md) (Emet / peg-hs 4ced2f0)

## 概要

[ADR 0143](../adr/0143-fix-strict-record-fields-and-dotted-ctor-lookup.md) の修正前（ベースライン `ac93f14` 相当の `/tmp/mimoid-rebench-0132/bench_direct_entry/bench_direct`）と修正後（`mimoid-hs --release` で同じソースを再コンパイルした `bench_direct_adr0143`）を、`tett23/peg-hs` `4ced2f077a70662ae7c5ee6ae9340bb416e0f51a` の Emet パーサ上で比較した。

最大常駐セットサイズ（`ru_maxrss`）および `peak memory footprint` はすべての計測条件で減少し、20KB 入力の `parse 1` で `ru_maxrss` が `-31,490,048 B`（`-3.64%`）、`parse 3` で `-58,654,720 B`（`-3.56%`）、`rss_direct 1` で `-20,299,776 B`（`-4.04%`）低下した。
一方、`instructions retired` は `+0.16%`〜`+0.45%` 微増し、`_mimoid_force` の top-of-stack サンプル比率は `10.93%` から `10.83%` とほぼ横ばいだった。
Emet の 1,256 件パリティ検査は全件通過した（`1256 passed / 0 failed`）。

## 計測環境と再現条件

- 計測日時: `2026-12-19T14:00:32Z`
- 環境: macOS `27.0` / `arm64` / Apple M1 Max（10 コア、64 GiB RAM）
- ベースコミット: `ac93f1478d3e451d0bc2e55f62a0c1975c80196c`（`origin/main`）
- `tett23/peg-hs` リビジョン: `4ced2f077a70662ae7c5ee6ae9340bb416e0f51a`（`libpeghs 4ced2f0`、ソースは `/tmp/mimoid-rebench-0132/bench_direct_entry/src` の未改変 `4ced2f0`）
- ドライバ: `/tmp/mimoid-rebench-0132/bench_direct_entry/driver_bench_direct.c`（`cc -O2`、`-lpthread`）。ドライバ仕様上、`parse 1` と `direct 1` は warmup 1 回 + 本計測 1 回、`rss_direct 1` は warmup 0 回 + 本計測 1 回、`parse 3` は warmup 1 回 + 本計測 3 回を実行する。
- 入力フィクスチャ:
  - 20KB: `tett23/emet/tests/fixtures/adr0063/sources/92b581dc8bb18a45.emet`（20,000 B）
  - 4KB: `tett23/emet/tests/fixtures/adr0063/sources/a275c32349f9fcf0.emet`（4,273 B）
- 出力一致確認（`dump_direct 1` 20KB）: 修正前後ともに終了コード `1`、出力長 `6,637,137` B、SHA-256 `1daf66460358ec27e10da23a4264fc67d869b98e05378e92bed9d487cba74438`

## A3: Emet 1,256 件パリティ検査

`parity_bulk.py --workers 4 --timeout 180` により、`peg-hs parse --interpret --ignore-predicates --no-ast --format cbor` と `bench_direct_adr0143 dump_direct 1` の終了コードおよび CBOR 出力バイト列を比較した。

| 対象 | 合計 | 通過 | 失敗 | タイムアウト | スキップ | 所要時間 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| ベースライン（`/tmp/peg-hs-investigate-2026-12-19/parity_all_1256.json`） | 1256 | 1256 | 0 | 0 | 0 | 171.343 s |
| [ADR 0143](../adr/0143-fix-strict-record-fields-and-dotted-ctor-lookup.md) 修正後 | 1256 | 1256 | 0 | 0 | 0 | 172.333 s |

## A4: `/usr/bin/time -l` による比較（n=1）

各モードを修正前・修正後で連続実行し、`/usr/bin/time -l` の出力を記録した。

| モード | 指標 | 修正前 | 修正後 | 差分 |
| --- | --- | ---: | ---: | ---: |
| `20KB parse 1` | `real` (s) | 8.96 | 10.18 | +1.22 |
| `20KB parse 1` | `iter=1 ms` | 4600.991 | 4670.213 | +69.222 |
| `20KB parse 1` | `instructions retired` | 110,404,960,586 | 110,899,714,947 | +494,754,361 (+0.45%) |
| `20KB parse 1` | `cycles elapsed` | 26,372,713,577 | 26,910,555,944 | +537,842,367 (+2.04%) |
| `20KB parse 1` | `ru_maxrss` (B) | 863,993,856 | 832,503,808 | -31,490,048 (-3.64%) |
| `20KB parse 1` | `peak memory footprint` (B) | 854,180,872 | 822,526,960 | -31,653,912 (-3.71%) |
| `20KB rss_direct 1` | `real` (s) | 5.96 | 5.95 | -0.01 |
| `20KB rss_direct 1` | `iter=1 ms` | 5959.312 | 5944.681 | -14.631 |
| `20KB rss_direct 1` | `instructions retired` | 71,415,081,058 | 71,528,368,603 | +113,287,545 (+0.16%) |
| `20KB rss_direct 1` | `cycles elapsed` | 17,850,511,525 | 17,804,509,469 | -46,002,056 (-0.26%) |
| `20KB rss_direct 1` | `ru_maxrss` (B) | 502,005,760 | 481,705,984 | -20,299,776 (-4.04%) |
| `20KB rss_direct 1` | `peak memory footprint` (B) | 490,488,600 | 470,074,112 | -20,414,488 (-4.16%) |
| `20KB direct 1` | `real` (s) | 12.24 | 12.99 | +0.75 |
| `20KB direct 1` | `iter=1 ms` | 6400.154 | 6865.154 | +465.000 |
| `20KB direct 1` | `instructions retired` | 142,543,441,314 | 142,885,009,094 | +341,567,780 (+0.24%) |
| `20KB direct 1` | `cycles elapsed` | 36,757,666,445 | 37,417,038,791 | +659,372,346 (+1.79%) |
| `20KB direct 1` | `ru_maxrss` (B) | 503,152,640 | 482,492,416 | -20,660,224 (-4.11%) |
| `20KB direct 1` | `peak memory footprint` (B) | 491,471,640 | 470,696,704 | -20,774,936 (-4.23%) |
| `4KB rss_direct 1` | `real` (s) | 1.91 | 1.81 | -0.10 |
| `4KB rss_direct 1` | `iter=1 ms` | 1911.448 | 1810.678 | -100.770 |
| `4KB rss_direct 1` | `instructions retired` | 18,238,336,287 | 18,268,957,314 | +30,621,027 (+0.17%) |
| `4KB rss_direct 1` | `cycles elapsed` | 5,600,694,591 | 5,474,623,645 | -126,070,946 (-2.25%) |
| `4KB rss_direct 1` | `ru_maxrss` (B) | 470,990,848 | 468,566,016 | -2,424,832 (-0.51%) |
| `4KB rss_direct 1` | `peak memory footprint` (B) | 456,999,656 | 454,410,984 | -2,588,672 (-0.57%) |

## A4: `/usr/bin/sample` による `_mimoid_force` サンプル数（`20KB parse 3`）

`parse 3` の起動 `0.5` 秒後から `5` 秒間、`1` ms 間隔で `/usr/bin/sample` を採取した。

| 指標 | 修正前 | 修正後 |
| --- | ---: | ---: |
| 総サンプル数 | 3,450 | 3,369 |
| `_mimoid_force` top-of-stack サンプル数（比率） | 377 (10.93%) | 365 (10.83%) |
| `grep -c '_mimoid_force'` | 2,908 | 2,875 |
| `Total number in stack`（上位 4 件） | 2,130 (+248), 307 (+360), 295 (+0), 107 (+588) | 2,009 (+248), 354 (+360), 316 (+0), 105 (+588) |
| `parse 3` `ru_maxrss` (B) | 1,646,821,376 | 1,588,166,656 (-3.56%) |

## 所見

正格フィールドの復元により、不要なサンク確保の減少が `ru_maxrss` と `peak memory footprint` の低下（20KB で約 `-3.6%`〜`-4.2%`）として現れた。
一方、`instructions retired` の微増（`+0.16%`〜`+0.45%`）と `_mimoid_force` 比率の横ばいは、[ADR 0143](../adr/0143-fix-strict-record-fields-and-dotted-ctor-lookup.md) の「リスクと緩和策」で予測されたとおり、`delay_strict` が `E::Var` に対しても一律に `force` を発行する既存挙動と整合する。
既知 WHNF 変数への不要な `force` 削減は、本 ADR のスコープ外として後続 ADR で検討する。
