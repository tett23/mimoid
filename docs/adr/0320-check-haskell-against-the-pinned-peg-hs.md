# ADR 0320: Haskell の確かめに使う peg-hs の版を libpeghs の固定に合わせる

Status: accepted-pending

## 文脈

mimoid の Haskell フロントエンド（`mimoid-hs`）が peg-hs の生成するパーサーをコンパイルできることは、二つのスクリプトで確かめる。
`scripts/check-peg-hs-syntax.sh` は [ADR 0048](0048-haskell-syntax-for-peg-hs-generated-parsers.md) の A1 と A2 を、`scripts/check-peg-runtime-mcor.sh` は [ADR 0049](0049-haskell-base-library-for-peg-runtime.md) の A2 を確かめる。
どちらの ADR も、使う peg-hs の版を `6643a41` と決めている。

しかし、`6643a41` は 2026-12-13 の版で、mimoid が今つなぐ `libpeghs` の版より古い。
`libpeghs` の版は `scripts/fetch-libpeghs.sh` が固定し、[ADR 0254](0254-update-peg-hs-head-b4d5179.md) から `b4d5179` である。
`6643a41` の確かめが通っても、今の peg-runtime をコンパイルできるとは言えない。

この ADR は、二つの確かめの版を `scripts/fetch-libpeghs.sh` の固定に合わせることを決める。
版の番号は ADR に書かないので、次に固定を上げるときは、この ADR を書き直さなくてよい。

## 調査した事項

### 二つの版の差

peg-runtime の `src` のモジュールは、`6643a41` では 7 個、`b4d5179` では 9 個である（`git ls-tree -r`）。
増えたのは `Peg.Runtime.Cbor.Direct` と `Peg.Runtime.Entry` で、`src` の差は 2,401 行の追加と 405 行の削除である（`git diff --shortstat`）。

`Handle` に書く関数の場所も変わった。
`6643a41` では `Cbor.hs` に `hPutCbor` があり、[ADR 0049](0049-haskell-base-library-for-peg-runtime.md) の A2 はこれを除いて確かめると決めている。
`b4d5179` では、`Handle` に書く関数は `Cbor/Direct.hs` の `hPutCbor` と `hPutParseResultCbor` である。
`Entry.hs` が `Cbor/Direct.hs` を読み込むので、`Cbor/Direct.hs` は入力から外せない。

### 今のスクリプトが止まる所

2026-12-25 に、PATH の `peg-hs` を使い、mimoid `f4f12875` で `scripts/check-peg-runtime-mcor.sh` を動かすと、次のとおりどちらの版でも失敗した。

| `PEG_HS_REV` | 結果 | 理由 |
| --- | --- | --- |
| 既定の `6643a41` | `unknown function 'PegRt.commitWindow'` | 使った `peg-hs` が新しく、`6643a41` の peg-runtime に無い関数を呼ぶコードを作った |
| `b4d5179` | `Cbor.hs still writes to a handle` | `Cbor.hs` の注釈にある `System.IO` に、書き出しの検査が当たった |

一つめの失敗は、`mimoid-hs` ではなく、渡した CLI の誤りである。
スクリプトの使いかたは `PEG_HS_REV` から作った CLI を求めているが、それを確かめていない。
`peg-hs --version` は `peg-hs 0.1.0.0` とだけ答えるので、版の番号からは食い違いが分からない。

### CLI の版の見分けかた

CLI の版は、peg-hs がコミットしている生成済みのモジュールとの比較で見分けられる。
`b4d5179` は、`conformance/bench/JsonRecover.hpeg` と、それから作った `conformance/bench/Conformance/Bench/JsonRecover.hs` を持つ。
PATH の `peg-hs` が作ったモジュールは、このファイルとバイト単位で同じだった。
`0.1.0-rc6` の CLI が作ったものは違い、`6643a41` がコミットしている同じファイルも違う。

### 新しい入力での結果

直したスクリプトは、mimoid `25278fe5` の上で、どちらも 0 で終わった。
入力は、peg-hs `b4d5179` の peg-runtime と、PATH の `peg-hs` が Emet `4d3ab5a` の文法から作ったモジュールである。
Apple M1 Max、macOS 27.0 で、リリースビルドの `mimoid-hs` を先に作り、スクリプトの全体を `/usr/bin/time -l` で一度ずつ測った。

| スクリプト | 結果 | user（秒） | 実時間（秒） | 最大 RSS（バイト） |
| --- | --- | ---: | ---: | ---: |
| `check-peg-runtime-mcor.sh` | 9 個のモジュールと `Grammar.hs` で 0、出力 4,028,665 バイト | 129.90 | 556.49 | 2,248,572,928 |
| `check-peg-hs-syntax.sh` | 構文エラーなし | 19.61 | 79.73 | 2,020,442,112 |

ほかの処理も動いていて、1 分間の負荷平均は 24 から 38 だったので、実時間は長めである。
比べる値として、`f4f12875` の `mimoid-hs` に同じ peg-runtime と Emet の文法を渡したときは、出力が 4,027,046 バイト、user が 127.68 秒、最大 RSS が 2,248,687,616 バイトだった。

`check-peg-hs-syntax.sh` は、モジュールを一つずつ渡すので、下ろしの段では `unknown module` で止まる。
[ADR 0048](0048-haskell-syntax-for-peg-hs-generated-parsers.md) の A2 は、この失敗を条件に含めない。

## 実装すること

1. 二つのスクリプトの `PEG_HS_REV` の既定を、`scripts/fetch-libpeghs.sh` の `PEG_HS_REV` の行から読む。環境変数 `PEG_HS_REV` があれば、今と同じくそれを使う。
2. 二つのスクリプトは、`mimoid-hs` をビルドする前に、渡された CLI で `PEG_HS_REV` の版の `conformance/bench/JsonRecover.hpeg` からモジュールを作り、その版がコミットしているものと比べる。違えばエラーにする。
3. `scripts/check-peg-runtime-mcor.sh` から、`hPutCbor` を取り除く処理と、書き出しの関数が残っていないかの検査を消す。peg-runtime の `src` の全てのモジュールを、そのまま入力にする。
4. 1 と 2 の処理は、二つのスクリプトが読み込む `scripts/peg-hs-check-common.sh` に置く。そのテスト `scripts/test-peg-hs-check.sh` を足し、`ci.yml` の、スクリプトのテストを並べた手順から動かす。
5. `docs/specifications.md` の、この二つのスクリプトの段落を書き直す。

### 固定を上げるときの手順

`scripts/fetch-libpeghs.sh` の固定を上げる変更では、上げた版の CLI を使って二つのスクリプトを動かし、結果をその変更の PR に書く。
失敗したときは、固定を上げる変更の中で直すか、直す変更が入るまで固定を上げない。

### 前の ADR のステータス

この ADR は、次の部分を置き換える。

- [ADR 0048](0048-haskell-syntax-for-peg-hs-generated-parsers.md) の A1 と A2。版だけを変え、確かめる内容は変えない。
- [ADR 0049](0049-haskell-base-library-for-peg-runtime.md) の A2。版を変え、ファイルと標準入出力に書く関数を除くことをやめる。

`scripts/check-peg-runtime-mcor.sh` が通ることを受けいれ条件にしている [ADR 0068](0068-haskell-cpp-and-library-syntax.md)、[ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md)、[ADR 0186](0186-erase-haskell-newtype-constructors.md)、[ADR 0187](0187-call-local-haskell-functions-directly.md) と、同じ入力を使う [ADR 0184](0184-call-c-functions-from-haskell.md) は変えない。
これらの条件は、直した後のスクリプトで確かめる。

## 実装しないこと

- 二つの確かめを CI で動かすこと。peg-hs の CLI のビルドと Emet の文法が要るので、今と同じく手で動かす。
- Emet の文法の版を固定すること。文法は、今と同じく引数で渡す。
- `Handle` に書く関数の動きを確かめること。この確かめは、コンパイルできることだけを見る。

## 不変条件

- I1: 使う版は、環境変数 `PEG_HS_REV` があればその値、無ければ `scripts/fetch-libpeghs.sh` の `PEG_HS_REV` の値である。版が決まらないか、peg-hs のクローンにそのコミットが無ければ、エラーで終わる。
- I2: 渡された CLI が `JsonRecover.hpeg` から作るモジュールが、使う版がコミットしているものとバイト単位で違えば、`mimoid-hs` をビルドする前にエラーで終わる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 環境変数なし、固定の行あり | 固定の版を使う | I1 |
| 環境変数あり、固定の行なし | 環境変数の版を使う | I1 |
| 環境変数なし、固定の行なし | エラー | I1 |
| クローンに無いコミット | エラー | I1 |
| 同じモジュールを作る CLI（絶対パスと相対パス） | 先へ進む | I2 |
| 違うモジュールを作る CLI | エラー | I2 |
| 無い CLI | エラー | I2 |

## 受けいれ条件

- A1: `scripts/check-peg-hs-syntax.sh` が、固定の版で 0 で終わる。すなわち、Emet の文法から作ったモジュールと `Peg/Runtime/Internal.hs` が構文エラーにならない。下ろしの段の失敗は、この条件に含めない。
- A2: `scripts/check-peg-runtime-mcor.sh` が、固定の版で 0 で終わる。すなわち、peg-runtime の `src` の全てのモジュールと、Emet の文法から作ったモジュールを入力にした `mimoid-hs --emit mcor` が 0 で終わる。

## テスト設計

不変条件は、`scripts/test-peg-hs-check.sh` が、小さい Git リポジトリと、CLI の代わりのスクリプトで確かめる。
テストの名前は `ADR 0320 I1: …` の形にし、境界の表の行を一つずつ確かめる。
受けいれ条件は、二つのスクリプトを手で動かし、出力を実装の PR に書く。

## トレードオフ

二つの確かめの版を、`libpeghs` とは別に固定する道もある。
しかし、同じリポジトリの版を二か所で持つと、今回のように片方だけが古くなる。
一か所にすると、固定を上げる変更が、peg-runtime をコンパイルできないために止まることがある。
これは、`mimoid-hs` が今の peg-runtime をコンパイルできなくなったことに早く気付くための代わりである。

CLI の比較は、peg-hs が `JsonRecover` の二つのファイルを移すか消すと、エラーになる。
その場合は、比べるファイルを選び直す。
また、`JsonRecover` では同じコードを作り、Emet の文法では違うコードを作る別の版があれば、見分けられない。

CLI をスクリプトの中でビルドすれば、食い違いは起きない。
しかし、GHC と cabal が要り、確かめの前に peg-hs 全体のビルドを待つことになるので、選ばない。

## 参考文献

- [peg-hs `b4d5179`](https://github.com/tett23/peg-hs/tree/b4d51798e4fbe344ccf54e8e5231fa6a3d793d49) の `packages/peg-runtime/src` と `conformance/bench`
- [peg-hs `6643a41`](https://github.com/tett23/peg-hs/tree/6643a4119444992d3e0ea0818041db06abeb0fe6) の `packages/peg-runtime/src`
