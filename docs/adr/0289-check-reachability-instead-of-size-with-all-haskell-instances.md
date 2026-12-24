# ADR 0289: 全てのインスタンスを残す Haskell のビルドは、大きさでなく到達で確かめる

Status: accepted-pending

## 文脈

[ADR 0240](0240-keep-haskell-instance-dictionaries-on-request.md) A3 は、`keep_all_instances` を有効にしてコンパイルした標本の Wasm を、`2,000,000` バイト未満に決めた。
標本は `main = print (foldr (+) 0 (replicate 20000 (1 :: Int)))` である。
この上限は、選択肢を有効にしたときの大きさが、増え続けないことを見るために置かれた。

[ADR 0181](0181-match-ghc-floating-point-functions.md) は、浮動小数点の関数を GHC と同じ値にする。
その実装を加えると、標本は `2,746,885` バイトになり、上限を超えた。

標本には、基本ライブラリの全てのインスタンスの辞書が残る。
辞書は `Floating Double` の全てのメソッドを指すので、`main` が使わない `sinh` の計算も出力に入る。
標準ライブラリに正しい実装を足すたびに、標本は必ず大きくなる。
固定の上限では、要る実装を足して増えたのか、要らない関数が残って増えたのかを分けられない。

この ADR は、A3 の上限を、出力に残る関数が全て要るものかを確かめる試験に置き換える。

## 調査した事項

調査は 2026-12-24 に行った。
mimoid は、[ADR 0181](0181-match-ghc-floating-point-functions.md) を実装する枝の `717d95b2` と、その前の main の `77549b17` である。

### 大きさの内訳

標本の Wasm は、main で `1,831,448` バイト、[ADR 0181](0181-match-ghc-floating-point-functions.md) の実装で `2,746,885` バイトである。
main の時点で、上限までの余裕は `168,552` バイトだった。

増えた関数の本体は、次のとおりである。

| 種類 | main（バイト） | [ADR 0181](0181-match-ghc-floating-point-functions.md)（バイト） | 差 |
| --- | ---: | ---: | ---: |
| `prim'` で始まる関数 | 37,432 | 613,733 | 576,301 |
| サンクの本体 | 565,489 | 731,891 | 166,402 |
| 末尾呼び出しの合流 | 24,024 | 109,233 | 85,209 |
| インスタンスとそのメソッド | 606,913 | 679,098 | 72,185 |

数表は文字列で持ち、データの節は全体で `22,121` バイトである。
`Double` と `Float` は、同じ関数を使う。

### 小さくする試み

次の変更を一つずつ試した。
どれも上限を下回らない。

| 変更 | 標本（バイト） |
| --- | ---: |
| `prim'` の関数を非公開にする（採用した） | 2,746,885 |
| 一つ目に、複数の場所から呼ぶ関数のインライン展開を、全てやめる変更を足す | 2,658,154 |
| 一つ目に、要らない例外の検査と、二度目の評価を除く変更を足す | 2,640,285 |

下の二つは試作で、残していない。

### 出力に残る関数

標本の中間表現には、1762 個の関数と、134 個のインスタンスがある。
`mimoid_entry` と全てのインスタンスの辞書から参照をたどると、1750 個に届く。
届かない 12 個は、`_hs_io_newref` のような、下ろしがいつも足す実行時の補助の関数である。
基本ライブラリの関数は、全て届く。

### emet の使いかた

emet の main（`c17d24b`）は、この選択肢を使わない。
`src/haskell_import.rs:1727-1735` は `HaskellCompileOptions` を二つ作るが、どちらも `keep_all_instances` を書かず、既定の `false` のままである。
この選択肢は、型クラスの制約を持つ Haskell の関数を emet から呼ぶ、後の段のためにある（[ADR 0240](0240-keep-haskell-instance-dictionaries-on-request.md) の文脈）。

emet は、取り込んだ Haskell の関数を全て非公開にする（`src/haskell_import.rs:2590`）。
mimoid の最適化は、公開の関数と入口から届かない関数を落とす（`crates/mimoid-ir/src/mcore/prune.rs:138`）。
したがって、emet がこの選択肢を使っても、使わない辞書は最適化で落ち、最後の出力には残らないと見られる。
これはソースを読んだ結論で、動かして確かめてはいない。

## 実装すること

### 試験

`languages/haskell/tests/adr0240.rs` の `adr0240_a3_sample_with_option_has_an_upper_bound` を消す。
代わりに、`languages/haskell/tests/adr0289.rs` で、次を確かめる。

- 標本を `keep_all_instances: true` でコンパイルした `core` の、基本ライブラリの関数は、`mimoid_entry` か、`HaskellInterface::instances` の `core_symbol` から、参照をたどって全て届く。
- 同じ標本の Wasm は、`Prelude__filter` を含まない。A3 のこの条件は変えない。

実行時の補助の関数（`_hs_` で始まる）は、一つ目の条件から外す。
利用者のモジュールの関数は、標本では `main` だけである。

### 大きさの記録

`keep_all_instances` の標本の大きさには、上限を置かない。
基本ライブラリに関数を足す ADR を実装するときは、足す前と後の標本の大きさを計る。
差が `100,000` バイトを超えたら、内訳とともに `docs/benchmarks/` に記録する。
この値は合否を決めず、記録を書くかどうかだけを決める。

### 変えないもの

選択肢を使わないビルドの上限（[ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md) A1 の `100,000` バイト）は変えない。
利用者のプログラムの大きさは、この上限が守る。

### ほかの ADR との関係

採択するときは、[ADR 0240](0240-keep-haskell-instance-dictionaries-on-request.md) のステータスに、次の部分を `replace` として記録する。

> A3 の「`2,000,000` バイト未満」と、テスト設計の `adr0240_a3_sample_with_option_has_an_upper_bound`

## 実装しないこと

- `Floating` の関数を小さくすること。要らない例外の検査を除く最適化は、速さにも効きうるので、別の ADR で決める。
- emet が使わない辞書を落とすことの確かめ。emet がこの選択肢を使う ADR で行う。
- 実行時の補助の関数を、使うときだけ足すこと。

## 不変条件

- I1: `keep_all_instances: true` でコンパイルした `core` の基本ライブラリの関数は、`mimoid_entry` か、残したインスタンスの辞書から届く。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| [ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md) の標本 | 届かない基本ライブラリの関数は 0 個 | I1 |
| `main = return ()` | 届かない基本ライブラリの関数は 0 個 | I1 |
| 標本の `core` に、誰も呼ばない関数を一つ足す | その関数を、届かないものとして見つける | I1 |

## 受けいれ条件

- A1: 新しい試験が CI の macOS と Linux で通る。
- A2: [ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md) と [ADR 0240](0240-keep-haskell-instance-dictionaries-on-request.md) の、ほかの試験が通る。

## テスト設計

`languages/haskell/tests/adr0289.rs` に置く。

- `adr0289_i1_kept_functions_are_reachable`: 表の始めの二行を確かめ、標本の Wasm に `Prelude__filter` が無いことも確かめる。
- `adr0289_i1_check_finds_an_unreachable_function`: 表の三行目。試験の側の調べかたが、届かない関数を見逃さないことを確かめる。

## トレードオフ

大きさの上限が無くなるので、届くが無駄に大きい関数は、試験で見つからない。
たとえば、インライン展開が増えて標本が 2 倍になっても、試験は通る。
この変化は、記録を読む人が見つける。
選択肢を使わないビルドでは、[ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md) A1 が見つける。

選ばなかった案は、次のとおりである。

- 上限を上げる案。[ADR 0181](0181-match-ghc-floating-point-functions.md) は一つで約 92 万バイトを足した。同じ大きさの追加をもう一度受け入れるなら、上限は `4,000,000` バイトになる。残りの標準ライブラリの追加がどれだけ増やすかは分からないので、この値も見込みでしかない。上限を超えるたびに、同じ判断を繰り返すことになる。
- インスタンス一つあたりの大きさで決める案。今は 1 個あたり約 `20,500` バイトである。今あるインスタンスの中身を正しくする変更では、数が変わらずに値だけが増える。固定の上限と同じ問題が残る。
- `Floating` の関数を小さくする案。試した範囲では `2,640,285` バイトまでしか減らない。上限を下回るには、短い計算を捨てて `Integer` の計算だけにするような変更が要り、速さを失う。

## 参考文献

- [ADR 0178: Haskell の基本ライブラリから到達しない関数のフロントエンドでの除去](0178-drop-unreachable-haskell-base-library-functions.md)
- [ADR 0240: `main` を持つ Haskell のビルドで到達しない辞書を落とし、呼び出し元が求めたときは全てのインスタンスの辞書を残す](0240-keep-haskell-instance-dictionaries-on-request.md)
- `tett23/emet` `c17d24b`: `src/haskell_import.rs:1727-1735,2590`
