# ADR 0363: Koka の呼び出し計画とホストエフェクト宣言を MCOR に保持する

Status: accepted-pending {"depends":["docs/adr/0357-run-pinned-popular-library-test-suites.md","docs/adr/0358-build-upstream-test-dependency-graphs.md"]}

## 文脈

Koka の呼び出しでは、型で選んだオーバーロード、実行時に渡す引数、ホストエフェクトの宣言を一緒に確定する必要がある。
人気ライブラリの固定入力では、型を決められずに止まる呼び出しと、MCOR を生成してからオブジェクト生成で見つかる不整合が観測された。
本 ADR は、観測した型情報を呼び出しの計画に渡し、MCOR からオブジェクトへ進む経路で失われる情報を保持する。

## 調査した事項

`docs/research/2026-12-26-popular-library-build-failures.md` の調査では、Koka の 329 ファイルから 143 個の MCOR を生成し、そのうち 2 件がオブジェクト生成で拒否された。
`koka-community/parsing` の `parsing` ディレクトリから `mimoid-koka ast-parser.kk --emit mcor -o <出力>` を実行すると、`tokens/range` が未解決で終了 1 だった。
先頭に `tokens/range.kk` を加えると、`ast-parser.kk:98:200` で `map` の候補が標準ライブラリの 7 モジュールにまたがり、曖昧として終了 1 だった。 [固定版の呼び出し箇所](https://github.com/koka-community/parsing/blob/4920721bc46b8c2d829da77ac30923687c8c9c26/parsing/ast-parser.kk#L98)。

`koka-lang/koka` の固定版の `lib/std/core.kk` と `lib/std/os/path.kk` は単体で `--emit mcor` に成功した。
続く `--emit obj --no-opt` では、前者の `std__core__result__show` の実引数 1 個と仮引数 3 個の不一致と、後者の `xhomedir` の `rt_env_into` 宣言の欠落を報告した。
結果の診断から、`show` の不足した実引数の出所や、宣言を失う分岐までは確定しない。
固定入力は [`core.kk`](https://github.com/koka-lang/koka/blob/480c8e8eb8f84f5498e52dc737b1d03465f8a854/lib/std/core.kk) と [`path.kk`](https://github.com/koka-lang/koka/blob/480c8e8eb8f84f5498e52dc737b1d03465f8a854/lib/std/os/path.kk#L282-L300) にある。

## 実装すること

型で候補を選ぶ際は、受け手から分かる型と、既に得られた期待型を [ADR 0061](0061-koka-type-directed-overloads-and-implicit-parameters.md) の候補の検査に渡す。
候補ごとに受け手、関数引数の型、戻り値の制約を同じ推論状態で適用する。
候補が一つに決まる場合は、選んだ定義と暗黙引数の計画を lowering で使う。
候補が残らない場合と複数残る場合は既存の診断を保持する。
[ADR 0309](https://github.com/tett23/mimoid/blob/1726b9d46b54f0a10393ddb0f71582c25d02cdf0/docs/adr/0309-use-checked-types-in-the-koka-frontend.md) の型不一致の扱いを補う。

直接呼び出しのアリティは、選んだ定義の実行時仮引数を基準にする。
必要な暗黙引数と既定引数は既存の解決規則で埋める。
型が関数値を期待する部分適用では、残りの引数を受け取るクロージャを作る。
未解決の実引数を埋められなければ、呼び出し位置で診断する。

`rt_env_into` を呼ぶ関数が最終モジュールに残る場合は、そのモジュールに既存 ABI の宣言を含める。
標準ライブラリとして取り込む経路と、標準ソースを直接入力する経路を同じ条件で扱う。
呼び出し位置、引数、宣言を MCOR に保存し、読み戻してオブジェクト生成できることを検証する。
環境変数の読み方と優先順位は調査時の [仕様](https://github.com/tett23/mimoid/blob/1726b9d46b54f0a10393ddb0f71582c25d02cdf0/docs/specifications.md#L1974-L1976) に従う。

## 実装しないこと

全オーバーロードの探索規則と、すべての 186 件の MCOR 失敗の解消は対象外とする。
Koka の任意の外部関数やホストエフェクトを追加すること、環境変数ホスト ABI の変更も対象外とする。
上流テストパッケージの依存は [依存グラフの ADR](0358-build-upstream-test-dependency-graphs.md) で扱う。

## 不変条件

- I1: 型制約に合う候補が一つの呼び出しはその定義を使い、合う候補が複数なら曖昧として停止する。
- I2: 生成した直接呼び出しの実引数の数は仮引数の数と一致し、部分適用は残りの実行時引数を取る関数値を返す。
- I3: 残った `rt_env_into` 呼び出しはホストエフェクト宣言と同じアリティを持つ。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 型付きのリストと `maybe` に同名の `map` を使う | それぞれの型に合う候補を選ぶ | I1 |
| 同じ型制約に合う候補が二つある | 呼び出し位置で曖昧と報告する | I1 |
| 選んだ定義を飽和させる場合と、一つ少なく関数値にする場合 | 直接呼び出しと、残り一つを取るクロージャになる | I2 |
| 標準ソースを直接渡す場合と通常の import で環境変数を読む場合 | 各経路で呼び出しと宣言が対応する | I3 |

## 受けいれ条件

- A1: `tokens/range.kk` と `ast-parser.kk` を同梱した固定入力で、98 行目の `map` で受け手に合う候補を一つ選ぶ。
- A2: 固定版の `lib/std/core.kk` と `lib/std/os/path.kk` から MCOR が生成され、それぞれの直接入力と MCOR の読み戻しから空でないオブジェクトを生成できる。
- A3: 型付き `map`、部分適用、環境変数を読む標本が参照 Koka と同じ結果を返す。

## テスト設計

`languages/koka/tests/adr0363.rs` に `root_adr0363_i1_a3_overloaded_map`、`root_adr0363_i2_a3_call_and_partial_application`、`root_adr0363_i3_a3_environment_effect_declaration` を置く。
`map` の試験では二つの受け手の型と、本当に候補を絞れない対照を用意する。
環境変数を読む標本は隔離したプロセスに `HOME` を渡して出力を比べる。
固定版の三つの入力は [固定版テストの ADR](0357-run-pinned-popular-library-test-suites.md) の取得済みの木を使用し、上記の再現コマンドとオブジェクト生成を実行する。
オブジェクト生成はソースから直接進む場合と、`--emit mcor` で保存したファイルを共通 CLI の `mimoid compile <入力.mcor> --emit obj --no-opt -o <出力.o>` に渡す場合を確かめる。

## トレードオフ

型が一意に決まるまで lower を待つ構成では、曖昧な候補を適当な定義に置き換える必要がなくなる。
直接呼び出しと部分適用を別に検査すると試験数は増えるが、実引数の不足と意図した関数値の結果を区別できる。

## 参考文献

- [調査時の Koka の環境変数エフェクトの宣言追加](https://github.com/tett23/mimoid/blob/1726b9d46b54f0a10393ddb0f71582c25d02cdf0/languages/koka/src/lower.rs#L4746-L4765)。
- [調査時の Koka の環境変数プリミティブ](https://github.com/tett23/mimoid/blob/1726b9d46b54f0a10393ddb0f71582c25d02cdf0/languages/koka/src/externs.rs#L1632-L1655)。
