# ADR 0254: libpeghs の固定を b4d5179 に上げ、CI の GHCRTS を外す

Status: proposed

## 文脈

mimoid の 6 言語（Haskell、Scala 3、OCaml 5、F# 8、Koka 3、Idris 2）のコンパイラは、構文解析に `tett23/peg-hs` の C ライブラリ `libpeghs` を使う。
[ADR 0154](0154-update-peg-hs-head-758ba17.md) は、その版を `758ba17` に固定した。

`758ba17` の `libpeghs` は、解析の途中で永久に止まることがある。
この版は GHC のランタイムシステム（RTS）を非移動型 GC（`--nonmoving-gc`）で起動し、ビルドに使う GHC 9.10.3 の RTS では、この GC に不具合があるからである。
mimoid の CI は、環境変数 `GHCRTS=--copying-gc` でコピー GC を選び、この停止を避けている（`021b217`）。
しかし、手元の試験や、配布したコンパイラを使う人の環境では、この回避は働かない。
実際に、2026-12-23 の手元の試験で、この不具合と見られる停止が一度起きた（[mimoid での停止](#mimoid-での停止)）。

peg-hs は、[peg-hs ADR 0158](https://github.com/tett23/peg-hs/blob/b4d51798e4fbe344ccf54e8e5231fa6a3d793d49/docs/adr/0158-default-libpeghs-to-the-copying-gc.md) で `libpeghs` の既定をコピー GC に戻した。
この ADR は、mimoid の固定をその変更を含む `b4d5179` に上げ、CI の回避を外すことを決める。

## 調査した事項

### 二つの版の差

`libpeghs` のソースの差は、RTS に渡す設定だけである。
`git diff --stat 758ba17 b4d5179 -- packages/peg-runtime packages/peg-grammar packages/peg-lsp packages/peg-clib/src packages/peg-clib/include packages/peg-clib/cbits cabal.project` が示すファイルは `packages/peg-clib/cbits/peghs.c` の一つで、`--install-signal-handlers=no -A64m --nonmoving-gc` から `--nonmoving-gc` を除いている。
文法の解釈と解析のコード、C の API は同じなので、ソースの上では、文法の挙動に変わるものは無い。

この間には `peg-hs parse` の変更（[peg-hs ADR 0157](https://github.com/tett23/peg-hs/blob/b4d51798e4fbe344ccf54e8e5231fa6a3d793d49/docs/adr/0157-isolate-ghc-import-path-of-parse.md)）も入ったが、`peg-hs` コマンドの変更であり、`libpeghs` には入らない。

### 停止しないことの確認

コピー GC の `libpeghs` では、停止を起こしやすくした条件でも停止が見つからなかったことを、peg-hs の[停止の確認の記録](https://github.com/tett23/peg-hs/blob/b4d51798e4fbe344ccf54e8e5231fa6a3d793d49/docs/benchmarks/2026-12-23-libpeghs-copying-gc-default.md)が示している。
この記録は、停止を起こしやすくする 2 ms の遅延を RTS に入れ、Koka の標準ライブラリを 3 本のスレッドで解析した結果である。

| `GHCRTS` | 実行した回数 | 停止した回数 |
| --- | ---: | ---: |
| なし | 281 | 0 |
| `--nonmoving-gc` | 13 | 4 |

計測に使ったのは `71b7be8` の `libpeghs` で、`71b7be8` と `b4d5179` の間に `packages/` と `scripts/` の差は無い。

コピー GC が止まらないと判断する根拠は、回数だけではなく、しくみにもある。
停止は印付けのスレッドを待つループで起き、コピー GC にはこのスレッドが無い。

遅延を入れない既定の設定では、`758ba17` の `libpeghs` も 394 回のうち一度も止まらず、実際に起きる頻度は分からない（[peg-hs ADR 0158](https://github.com/tett23/peg-hs/blob/b4d51798e4fbe344ccf54e8e5231fa6a3d793d49/docs/adr/0158-default-libpeghs-to-the-copying-gc.md)）。
記録の環境は macOS（arm64）であり、Linux での停止の再現は未確認である。

### mimoid での停止

2026-12-23 に、mimoid の `adr0166` の試験のプロセスが、手元の macOS（arm64）で 65 分たっても終わらず、止められた。
止める前に取った `sample` の記録で、次のことを確かめた。

- 試験が読み込んでいた `libpeghs.dylib` の UUID は、`758ba17` のものと同じである。
- Haskell のソースを解析する 1 本のスレッドが、1,844 回の採取の全てで、RTS の `updateRemembSetPushStack` の中にいた。
- その位置（RTS の先頭から `0x43f50` と `0x43f58`）は、[peg-hs ADR 0158](https://github.com/tett23/peg-hs/blob/b4d51798e4fbe344ccf54e8e5231fa6a3d793d49/docs/adr/0158-default-libpeghs-to-the-copying-gc.md) が逆アセンブルで示した、フラグを読み直さないループと同じである。

したがって、この停止の原因も同じ不具合だと推測する。
一度の観察であり、同じ条件で再現させてはいない。

### 固定を上げた後に同じ停止が起きるか

`b4d5179` の `libpeghs` は、`GHCRTS` で非移動型 GC を選ばない限り、このループに入らない。
[GHC 9.10.3 の RTS のソース](https://github.com/ghc/ghc/tree/3f4d7d38b9661435bdde981451ac50c4335ed090/rts)で、次の順に確かめた。

1. `updateRemembSetPushStack` を呼ぶのは `dirty_STACK`（`rts/sm/Storage.c:1525`）だけで、`nonmoving_write_barrier_enabled` が真のときに限る。
2. この変数を真にするのは、非移動型 GC の並行の印付けを始める所（`rts/sm/NonMoving.c:1090`）だけである。
3. 非移動型 GC の回収は、`RtsFlags.GcFlags.useNonmoving` が真のときにだけ呼ばれる（`rts/sm/GC.c:861` と `893`）。
4. `useNonmoving` の初期値は偽で（`rts/RtsFlags.c:168`）、真にするのは RTS のオプションの `--nonmoving-gc` と `-xn` だけである。`b4d5179` の `peghs.c` は、どちらも渡さない。

上流の GHC は、このフラグの読み書きを atomic な操作に変えた（[`75e629bf39`](https://github.com/ghc/ghc/commit/75e629bf3965ff523df53fba3576a0bd9950d156)）。
この修正は GHC 9.10.3 に入っていないので、`GHCRTS` に `--nonmoving-gc` か `-xn` を設定すると、固定を上げた後も同じ停止が起きうる。
また、ほかの原因による停止が無いことまでは、この調査からは言えない。

### mimoid で固定を参照する所

`git grep 758ba17` のうち、コミット済みの ADR と `docs/benchmarks/` の記録を除くと、固定を参照するのは次の 12 件である。

- CI: `.github/workflows/` の `ci.yml`、`bench-compare.yml`、`compiler-release.yml`、`nightly.yml`、`official-tests.yml`
- スクリプトとビルド: `scripts/fetch-libpeghs.sh`、`scripts/build-languages.sh`、`scripts/package-compilers.sh`、`languages/common/link.rs`
- 文書: `docs/specifications.md`、`README.md`、`README.ja.md`

CI で `GHCRTS` を設定しているのは、`ci.yml` の 5 か所である。

### 計測

固定を上げると、`print (3 :: Int)` をビルドする `mimoid-hs` の命令の数は 22%、最大 RSS は 21% 減る。
次の表は、同じ `mimoid-hs` が読み込む `libpeghs` だけを変え、`GHCRTS` を設定せずに 10 回ずつ計った中央値である（[計測の記録](../benchmarks/2026-12-23-libpeghs-copying-gc.md)）。

| 指標 | `758ba17` | `b4d5179` | 比 |
| --- | ---: | ---: | ---: |
| 命令（百万） | 20,952 | 16,253 | 0.776 |
| CPU 時間（秒） | 2.43 | 1.91 | 0.788 |
| 最大 RSS（MiB） | 583.5 | 462.4 | 0.792 |

出力の実行ファイルと mCore は、二つの版でバイト単位で同じだった。
記録にある `57e6299` は、枝を載せ直す前のコミットであり、main の `87f8e0e` にこの ADR の固定と文書の変更だけを載せたものである。

### 試験

`b4d5179` の `libpeghs` をつなぎ、`GHCRTS` を設定せずに macOS（arm64）で動かした `languages/haskell` の試験は、`adr0118` の 4 件、`adr0187` の 5 件、`adr0189` の 11 件、`e2e` の 84 件が全て通った。
Linux と、ほかの 5 言語の試験は、まだ動かしていない。

## 実装すること

1. `scripts/fetch-libpeghs.sh` の `PEG_HS_REV` を `b4d51798e4fbe344ccf54e8e5231fa6a3d793d49` に、`VERSION` を `b4d5179` に変える。
2. 調査した事項に挙げたほかの 11 件の参照を、`b4d5179` に変える。
3. `ci.yml` の `GHCRTS: --copying-gc` を 5 か所とも外し、停止を説明する注釈も除く。
4. `docs/specifications.md` に、`libpeghs` の既定がコピー GC であることと、`GHCRTS` に `--nonmoving-gc` と `-xn` を設定してはならないことを書く。
5. `docs/specifications.md`、`README.md`、`README.ja.md`、`scripts/fetch-libpeghs.sh` の注釈にある固定の ADR の並びに、この ADR を足す。

### 前の ADR のステータス

この ADR は、[ADR 0154](0154-update-peg-hs-head-758ba17.md) の全体を置き換える。
[ADR 0154](0154-update-peg-hs-head-758ba17.md) が決めたのは `758ba17` への固定だけだからである。
そのステータスは今 `accepted-pending` だが、固定の変更は main に入っているので、`superseded-pending` にはしない。
それより前に固定を決めた ADR は、これまでの更新でも置き換えの記録を付けていないので、変えない。
採択のときに、そのステータスの値を `superseded [{"part":null,"by":["docs/adr/0254-update-peg-hs-head-b4d5179.md"]}]` にする。

## 実装しないこと

- `libpeghs` をビルドする GHC の版は、9.10.3 から変えない。
- `GHCRTS` で `--nonmoving-gc` か `-xn` を選んだときに、mimoid の側で拒否したり置き換えたりしない。
- `bin/scala3-parse-bench` の `GHCRTS` の既定（`-A4m -c`）は変えない。計測の条件であり、停止の回避ではない。
- コミット済みの ADR、`docs/audits/`、`docs/benchmarks/` の古い版の記述は変えない。

## 不変条件

- I1: `scripts/fetch-libpeghs.sh` は、`b4d51798e4fbe344ccf54e8e5231fa6a3d793d49` のソースから `libpeghs` を作り、`include/peghs.h` と `lib/libpeghs.a` を `languages/.libpeghs/b4d5179`（または `LIBPEGHS_CACHE_DIR`）に置く。
- I2: `.github/`、`scripts/`、`languages/` は、`758ba17` の `libpeghs` を参照しない。
- I3: `.github/` のワークフローは、`GHCRTS` を設定しない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 置き場所が空のときに `scripts/fetch-libpeghs.sh` を動かす | `b4d5179` の `libpeghs` ができる | I1 |
| `b4d5179` が置いてあるときに動かす | 作り直さずに終わる | I1 |
| `PEG_HS_SRC` に別のコミットの作業コピーを渡す | コミットが違うというエラーで終わる | I1 |
| `git grep 758ba17 -- .github scripts languages` | 一致が無い | I2 |
| `git grep GHCRTS -- .github` | 一致が無い | I3 |

## 受けいれ条件

- A1: `GHCRTS` を設定せずに、`languages/haskell` の `e2e`、`adr0118`、`adr0187`、`adr0189` の試験が通る。
- A2: `GHCRTS` を外した CI の `languages`、Haskell の e2e、Koka のジョブが、Linux と macOS で通る。
- A3: `print (3 :: Int)` のビルドの命令の数と最大のメモリーを、前後の `libpeghs` で計り、`docs/benchmarks/` に記録している。

## テスト設計

新しい自動のテストは足さない。
変えるのは固定する版と CI の設定であり、解析の結果は今ある言語ごとの試験が確かめるからである。

- I1: 空の置き場所で `scripts/fetch-libpeghs.sh` を動かし、続けてもう一度動かす。別のコミットの作業コピーでも動かす。
- I2、I3: 境界の表の `git grep` を動かす。
- A1: 手元で、`env -u GHCRTS` を付けて四つの試験を動かす。
- A2: PR の CI の結果を見る。
- A3: `/usr/bin/time -l` で命令の数と最大のメモリーを計る。

## トレードオフ

配布したコンパイラが解析の途中で止まる原因を除けるが、大きな入力では、古い世代の GC の最大の停止時間が延びる。
[peg-hs ADR 0158](https://github.com/tett23/peg-hs/blob/b4d51798e4fbe344ccf54e8e5231fa6a3d793d49/docs/adr/0158-default-libpeghs-to-the-copying-gc.md) の 151 KB の入力の計測では、非移動型 GC の 783 ms に対し、コピー GC は 1,420 ms だった。
これは負荷の高い機械での経過時間で、CPU 時間では 113 ms に対し 241 ms である。
コンパイラは解析を終えると終了するので、応答の途切れよりも、全体の時間とメモリーのほうが重要である。
同じ ADR の計測では、計 598 KB の標準ライブラリの解析で、CPU 時間は 6.7 秒から 5.1 秒に、最大 RSS は 352 MiB から 212 MiB に減った。

`GHCRTS` で非移動型 GC を選ぶ手段は残るので、設定した人の環境では、固定を上げた後も同じ停止が起きうる。

固定を変えると、CI のキャッシュの鍵も変わる。
そのため、最初の実行では `libpeghs` をソースから作り直す時間がかかる。

## 参考文献

- [ADR 0154](0154-update-peg-hs-head-758ba17.md)
- [peg-hs ADR 0157](https://github.com/tett23/peg-hs/blob/b4d51798e4fbe344ccf54e8e5231fa6a3d793d49/docs/adr/0157-isolate-ghc-import-path-of-parse.md)
- [peg-hs ADR 0158](https://github.com/tett23/peg-hs/blob/b4d51798e4fbe344ccf54e8e5231fa6a3d793d49/docs/adr/0158-default-libpeghs-to-the-copying-gc.md)
- [GHC 9.10.3 の RTS のソース](https://github.com/ghc/ghc/tree/3f4d7d38b9661435bdde981451ac50c4335ed090/rts)
- [GHC のコミット `75e629bf39`](https://github.com/ghc/ghc/commit/75e629bf3965ff523df53fba3576a0bd9950d156)
- [コピー GC を既定にした libpeghs の停止の確認（2026-12-23）](https://github.com/tett23/peg-hs/blob/b4d51798e4fbe344ccf54e8e5231fa6a3d793d49/docs/benchmarks/2026-12-23-libpeghs-copying-gc-default.md)
