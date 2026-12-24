# ADR 0296: ブラウザの Wasm で、深い評価を複数のスタックに分ける

Status: superseded [{"part":null,"by":["docs/adr/0301-suspend-deep-wasm-evaluation-to-the-heap.md"],"kind":"replace"}]

## 文脈

`foldr (+) 0 [1 .. 100000]` は、GHC と mimoid のネイティブでは動くが、Wasm ではスタックがあふれて止まる。
`foldl`、`iterate`、`scanl`、`mapM`、`Data.Map` の `fromListWith` なども同じである。

原因は、サンク（まだ求めていない式を表す値）の連なりである。
一つのサンクを求める途中で次のサンクを求めるので、連なりの長さだけ呼び出しが重なる。
Chrome の Web Worker では、`foldr` は深さ 520、`foldl` は 678 までしか動かない（[ADR 0182](0182-run-haskell-on-large-stacks.md) の「調査した事項」の 3）。

これまでの ADR は、この形を次のように扱っている。

| ADR | 扱う形 | この件に効くか |
| --- | --- | --- |
| [0157](0157-reduce-deep-thunk-force-stack-depth.md) | サンクの結果が、また別のサンクである連なり | 効かない。`x + 次` は、次を求めた後に足し算が残る |
| [0160](0160-iterative-non-tail-force-continuation-stack.md) | サンクの本体が、先頭で別のサンクを求めるもの | 一部だけ。関数の呼び出しを経ると効かない |
| 0182 | ネイティブと Node.js と wasmtime で、大きなスタックを使う | 効かない。ブラウザには、スタックを大きくする方法が無い |
| [0237](0237-keep-tail-calls-through-closures.md) | クロージャを通る末尾呼び出し | 効かない。サンクの連なりは末尾呼び出しでない |

0182 は、ブラウザで動かない深さが残ることを認め、動かすのに要るものを書いて、実装しないと決めた。
Aleph は、プレビューの Wasm を Web Worker で動かしている。
スタックを大きくできない場所で、長いリストを扱うプログラムが止まる。

この ADR は、ブラウザ向けの Wasm で、評価が深くなったら新しいスタックに移って続けることを決める。

## 調査した事項

調査は 2026-12-24 に、macOS 27.0 の aarch64 で行った。
GHC は 9.10.3、Node.js は 26.15.0（V8 14.6）、JavaScriptCore は macOS 27.0 に付属の `jsc` である。
試作は、mimoid の `ece6d584` に、[ADR 0295](0295-lower-haskell-boolean-operators-to-branches.md) の試作と、この ADR の仕組みを載せたものである。
「今の版」は、`ece6d584` より前の、リストのループを直した版（`587978bd` にあたる）に、0295 の試作だけを載せたものである。
二つの版の間の変更は、Haskell の型の読み取りと型推論だけである。
Chrome と Safari のアプリ、Aleph の webview では動かしていない。

### 使う仕組み

JavaScript Promise Integration（JSPI）は、Wasm から呼んだ JavaScript の関数が `Promise` を返す間、Wasm を止めておく仕組みである。
`WebAssembly.promising` で包んだ関数は、呼ぶたびに自分のスタックの上で動く。
したがって、深くなった所で JavaScript を呼び、そこから Wasm を `promising` で呼び直すと、残りの評価は空のスタックで続く。

0182 は、JSPI を採らなかった。
切り替えた先のスタックも 984 KiB であることと、呼び出しが非同期になることが理由である。
一つのスタックを大きくするのでなく、いくつもつなぐ使いかたは、調べていなかった。

`WebAssembly.promising` と `WebAssembly.Suspending` は、上の Node.js と `jsc` のどちらでも、フラグ無しで使えた。

### 試作

サンクを求める関数 `force` の入口で、重なりの数を数える。
数が上限に届き、渡された値がまだ求めていないサンクなら、JavaScript を呼んで新しいスタックで求める。
試作は、もう求めてある値でも数を数える点が、「実装すること」と違う。
Wasm の大きさは、比べた四つのプログラムで、どれも 142 バイト増えた。

次の表は、10 万要素で動かした結果である。
上限は 100 にした。
どの行も、今の版はあふれて止まり、試作は V8 と JavaScriptCore の両方で GHC と同じ値を出した。
「大きなスタック」は、試作の無い版を、スタックが 1 GiB の Node.js の `Worker` で動かした時間である。
どれも 1 回だけ測った。

| 式 | 試作、V8（ms） | 試作、JavaScriptCore（ms） | 大きなスタック（ms） |
| --- | --- | --- | --- |
| `foldr (+) 0 xs` | 230 | 984 | 88 |
| `foldl (+) 0 xs` | 103 | 205 | 72 |
| `iterate (+ 1) 0 !! n` | 105 | 150 | 53 |
| `scanl (+) 0 xs` の最後 | 122 | 210 | 79 |
| `scanr (+) 0 xs` の先頭 | 150 | 239 | 104 |
| `mapM`（`Maybe`） | 291 | 2,801 | 186 |
| `partition even xs` | 369 | 2,283 | 163 |
| `transpose [xs, xs]` | 504 | 1,002 | 158 |
| `mapAccumL` | 311 | 597 | 113 |
| `Data.Map` の `foldr` | 5,001 | 4,394 | 5,693 |
| `Data.Map` の `fromListWith` | 391 | 585 | 417 |
| 状態を組で返す、末尾でない再帰 | 172 | 381 | 86 |
| 正格でない蓄積引数のループ | 290 | 594 | 140 |

`foldr1`、`foldl1`、`asum`、`sequence`、`Either` の `traverse`、引数で受け取った関数を挟む再帰でも、同じ値が出た。
深い所で投げた `error` を `try` で受ける形も、mimoid のネイティブと同じ値になった。

100 万要素でも、三つの式を動かした。

| 式 | 試作、V8 | 試作、JavaScriptCore | 大きなスタック |
| --- | --- | --- | --- |
| `foldr (+) 0 xs` | 2,762 ms、1,225 MB | 10,600 ms | 1,221 ms、1,053 MB |
| `foldl (+) 0 xs` | 1,877 ms、1,046 MB | 2,189 ms | 827 ms、968 MB |
| `iterate (+ 1) 0 !! n` | 1,568 ms、1,001 MB | 2,550 ms | 870 ms、843 MB |

メモリは、`node` の最大常駐の大きさである。

### 直らない形

試作でも、次の形は 10 万回であふれる。
サンクを通らず、クロージャの呼び出しだけが重なるためである。

- 自作の `mapM_`、`replicateM_`、`Either` の `foldM`、継続を渡すループ。0237 が扱う末尾呼び出しの形である。
- `IO` の `mapM`。結果を後で組み立てるので、末尾呼び出しでない所がある。0237 で直るかは、確かめていない。

### 上限の選びかた

上限を変えて、五つの式を動かした。
25、50、100、200 では全て通り、400 では V8 の `mapM` があふれた。
25 では、V8 の最大常駐の大きさが、100 のときより 22 から 64 MB 増えた。
V8 では、上限を 100 から 400 に上げると、時間が 1 割から 5 割減った。

### 浅いプログラムの速さ

重なりが上限に届かないプログラムを、新しいスタックを使わずに動かした。
値は、Node.js で今の版と試作を交互に動かした、全ての回の最小の時間である。
計測の間、同じ機械で別の処理が動いており、同じ版でも最小の時間が 2 倍ほど揺れた。
この計測からは、数え上げの費用があるとも無いとも言えない。

| プログラム | 今の版（ms） | 試作（ms） |
| --- | --- | --- |
| 木の比較、整列の確かめ、文字の判定 | 3,307 | 4,142 |
| 10 万要素の整列 | 1,077 | 994 |
| 10 万要素の `show` | 264 | 269 |
| 100 万回のループ | 1,224 | 1,354 |

### 関数を特殊化する案の見込み

`foldr` に渡す関数が決まっているとき、`foldr` をその関数専用の再帰に作りかえると、サンクを作らずに済む場合がある。
作りかえた後の形を手で書いて動かした。

| 手で書いた形 | 今の Wasm の 10 万要素 |
| --- | --- |
| `foldr (+)`、条件で足す `foldr`、`foldl (+)`、組を蓄積する `foldl` | 通る |
| `Maybe` の `mapM` | 通る |
| `foldr max` | あふれる |

`iterate`、`scanl`、`partition`、`fromListWith` は、値そのものがサンクの連なりになるので、特殊化では直らない。

## 実装すること

1. `CompileOptions` に、Wasm の深い評価の扱いを表す `wasm_stack` を足す。既定は今と同じ `Host` である。
2. `Chained` のとき、`force` の入口に重なりの数え上げと、新しいスタックへの切り替えを出す。
3. JavaScript の側の部品 `languages/common/js/chained-stack.mjs` を置く。
4. mimoid の言語の実行ファイルに、`--wasm-stack <host|chained>` を足す。
5. [仕様](../specifications.md)に、選びかた、モジュールの取り込みと公開、呼ぶ側の約束を書く。仕様の、0182 によるホストごとの設定の説明にも、この方法を足す。

### 切り替えの条件

`force` は、値がもう求めてあるか、サンクでなければ、今と同じにすぐ返す。
求めていないサンクのときだけ、重なりの数 `d` を見る。

- `d` が 100 より小さいとき、`d` を 1 増やして今のスタックで求め、終わったら 1 減らす。
- `d` が 100 のとき、取り込んだ関数 `mimoid.force_on_new_stack` にサンクを渡し、返った値を使う。

上限が 100 なら、984 KiB のスタックで、1 段（`force` の重なり一つ）あたり約 10 KB を使える。
値はモジュールに定数で埋め、利用者には選ばせない。

### モジュールの取り込みと公開

| 名前 | 種類 | 中身 |
| --- | --- | --- |
| `mimoid.force_on_new_stack` | 取り込む関数 `(i64) -> i64` | 渡したサンクを、新しいスタックで求めて返す |
| `__mimoid_force` | 公開する関数 `(i64) -> i64` | 今のスタックでサンクを求める |
| `__mimoid_stack_depth` | 公開する、書きかえられる `i32` の大域変数 | 重なりの数 `d` |

`__mimoid_force` には、[ADR 0193](0193-report-exceptions-that-leave-library-functions.md) の、公開の関数の包みを付けない。
この関数は評価の途中で呼ばれるので、例外の印を消さずに返し、呼び出した側の `force` に例外を伝える。

### JavaScript の部品

`chained-stack.mjs` は、`instantiateChained(module, imports)` を公開する。
この関数は、次のことをする。

1. `force_on_new_stack` を `WebAssembly.Suspending` で包んで取り込ませる。この関数は、`d` を控えて 0 にし、`await` を一度はさんでから、`promising` で包んだ `__mimoid_force` を呼び、終わったら `d` を戻す。
2. 公開された関数を `promising` で包み、`Promise` を返す関数にする。
3. 前の呼び出しが終わる前に次の呼び出しが来たら、終わるまで待たせる。

`await` をはさむのは、JavaScript の側の呼び出しが重ならないようにするためである。
Wasm のトラップか、スタックのあふれの `RangeError` が起きたインスタンスは、続けて使えない。
後の呼び出しの `Promise` も、同じ `Error` で失敗させる。
Haskell の例外は、0193 のとおりに公開の関数から戻るので、これに当たらない。

JSPI の無い環境では、`instantiateChained` が、その旨の `Error` を投げる。

### 前の ADR との関係

この ADR は、0182 の決定のうち、ブラウザの Wasm についての部分を変える。
ネイティブ、Node.js、wasmtime の扱いは変えない。

| 0182 の部分 | 関係 |
| --- | --- |
| トレードオフの第二の代替案のうち、JSPI を採らないこと | 置き換える。大きなスタックを一つ得るためでなく、既定の大きさのスタックをつなぐために JSPI を使う。stack switching の提案を採らないことは変えない |
| 「実装しないこと」の、Wasm のスタック切り替えと、ブラウザで深い再帰を動かすための変換を入れないこと | 置き換える。`Chained` を指定したときに入れる |
| 「実装しないこと」の、Wasm の JavaScript の部品を mimoid の成果物として出さないこと | 置き換える。`chained-stack.mjs` だけを出す。ホスト用の実行器は出さない |
| 「実装すること」の 5 の表と 9 の表の、ブラウザと Aleph の webview の行、7 の、ホストがスタックを大きくできない環境の上限 | 補う。`Host` では今のままである。`Chained` では、サンクの連なりがこの上限を受けない |

0157 と 0160 の仕組みは変えない。
0237 と 0295 には依存しない。どちらが先に入っても、この ADR を実装できる。

採択のとき、この ADR の `Status` は `accepted-pending` にする。
0182 は実装を終えているので、その `Status` は `superseded` のまま、今の項目の後に次の二つを足す。

```
{"part":"トレードオフの第二の代替案のうち JSPI を採らないことと、「実装しないこと」のうち、Wasm のスタック切り替えとブラウザで深い再帰を動かすための変換を入れないこと、Wasm の JS のグルーを成果物として出さないこと","by":["docs/adr/0296-chain-wasm-stacks-for-deep-evaluation.md"],"kind":"replace"},
{"part":"「実装すること」の 5 と 9 の表のブラウザと Aleph の webview の行と、7 の上限","by":["docs/adr/0296-chain-wasm-stacks-for-deep-evaluation.md"],"kind":"supplement"}
```

実装を終えたら、この ADR を `accepted` にする。

## 実装しないこと

- `Chained` を既定にすること。呼び出しが非同期になるので、同期で呼ぶ今のホストが動かなくなる。
- `wasm32-unknown-unknown` 以外の対象と、マルチスレッドモードの出力への対応。`Chained` を指定したらコンパイルのエラーにする。wasmtime と Node.js は、0182 のとおり、スタックを大きくして動かす。
- クロージャの呼び出しだけが重なる形。末尾呼び出しは 0237 で扱い、残りは 0237 の後に測り直す。
- `foldr` などの特殊化。「関数を特殊化する案の見込み」のとおり、同期のホストでも一部の式が通るようになるが、最適化の新しい段が要るので、別の ADR で扱う。
- Aleph の側で `Chained` を使うこと。Aleph の ADR で決める。

## CLI の呼び出しとヘルプ

```
mimoid-hs Main.hs -o main.wasm --target wasm32-unknown-unknown --wasm-stack chained
```

```
--wasm-stack <host|chained>   deep evaluation on Wasm: use the stack of the host (default), or
                              continue on new stacks through JavaScript Promise Integration
```

使えない対象では、次のように終える。

```
error: --wasm-stack chained needs --target wasm32-unknown-unknown and a single thread (ADR 0296)
```

## 型とデータ構造

```rust
/// How a Wasm module evaluates chains of thunks that are deeper than the stack (ADR 0296).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum WasmStackMode {
    /// On the stack that the host gives.
    #[default]
    Host,
    /// On new stacks, through `mimoid.force_on_new_stack`.
    Chained,
}

pub struct CompileOptions {
    // The fields of today, and:
    pub wasm_stack: WasmStackMode,
}
```

## 不変条件

- I1: `Chained` の結果と、プログラムの中で受ける例外は、大きなスタックで動かした `Host` の結果と同じである。
- I2: サンクの連なりの深さは、メモリが足りる限り、結果に影響しない。
- I3: `Host` の出力は、この ADR の前とバイト単位で同じである。
- I4: 一つのインスタンスで、二つの呼び出しが同時に進まない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 「試作」の表の、10 万要素の式 | GHC と同じ値 | I1, I2 |
| 深さ 100、101、20 万の `foldr (+)` | GHC と同じ値 | I2 |
| 深さ 10 万の `foldr` の底の `error` を `try` で受ける | `Host` と同じ値 | I1 |
| `wasm_stack` を指定しない今の試験の出力 | 変わらない | I3 |
| 深い評価の途中で、もう一度公開の関数を呼ぶ | 先の呼び出しの後に動き、どちらも正しい値 | I4 |
| `--target wasm32-wasip1 --wasm-stack chained` | 上のエラー | - |

## 受けいれ条件

- A1: 不変条件の表の全ての行が、Node.js の既定のスタックで期待のとおりになる。
- A2: `Chained` の Wasm の大きさの増え方が、どの試験のプログラムでも 512 バイト以下である。
- A3: 「浅いプログラムの速さ」の四つのプログラムが実行した命令の数が、`Host` の 1.05 倍以下である。
- A4: ヘッドレスの Chrome の Web Worker と、メンテナーの macOS の Safari の Web Worker で、10 万要素の `foldr (+)` と `Maybe` の `mapM` が GHC と同じ値を出す。

## テスト設計

`languages/haskell/tests/adr0296.rs` に、次の試験を置く。
期待の値は、GHC 9.10.3 の出力である。

- `adr0296_i1_i2_deep_thunks_match_ghc`: 表の式と、上限の前後の深さを動かす。
- `adr0296_i1_exceptions_cross_stacks`: 新しいスタックで投げた例外を、元のスタックで受ける。
- `adr0296_i3_host_mode_is_unchanged`: `Host` のモジュールに、上の取り込みと公開が無いことを確かめる。
- `adr0296_i4_calls_do_not_overlap`: 終わらないうちに二つ目を呼ぶ。
- `adr0296_a2_size`: 大きさの差を確かめる。
- `adr0296_unsupported_targets`: エラーの文を確かめる。

A3 は、Linux の `perf stat` で、Node.js の命令の数を数える。
A4 は、同じプログラムを埋めた HTML を作る。
Chrome は 0182 と同じく `--headless=new --dump-dom` で確かめ、Safari はメンテナーが手で開いて確かめる。

## トレードオフ

### 深い評価を続ける場所

| 案 | 良い所 | 悪い所 |
| --- | --- | --- |
| スタックをつなぐ（この案） | 測った全てのサンクの連なりが通る。生成する関数を変えず、増えるのは約 142 バイト | 呼び出しが非同期になる。JSPI が要る。深いとき、大きなスタックの 0.9 倍から 3.2 倍の時間がかかる（V8） |
| 評価の続きをヒープに置く | 同期のまま、どのホストでも動く | 0182 の文脈にある計測で、Wasm が 1.78 倍になった。0182 がこの理由で退けた |
| 埋め込む側にスタックの大きさを決めてもらう | 最も速い。同期のまま | ブラウザには、決める方法が無い。Node.js と wasmtime では、0182 でもう採っている |
| `foldr` などを特殊化する | 同期のまま。サンクが減る | 直るのは一部の形だけである |
| 何もしない | 費用が無い | ブラウザで、深さ 500 から 700 を超える評価が止まる |

評価の続きをヒープに置く案は、この ADR では試作していない。
大きさの値は、0182 が引いた、以前の案の計測である。

### JavaScriptCore の遅さ

JavaScriptCore は、`mapM` と `partition` で V8 の 6 倍から 10 倍の時間がかかった。
止めるときに、スタックの中身をヒープへ写すためと見られる（推測）。
今は止まる計算なので、遅くても値が出るほうを採る。

### 1 段が大きい関数

上限の 100 は、1 段が平均で 10 KB を超える関数が続くと足りない。
測った式で最も大きかった `mapM` は、200 段で通り 400 段であふれたので、1 段は平均で 2.5 KB から 4.9 KB である。
残りの大きさを Wasm から知る方法が無いので、段の数で決める。

### JSPI の無いブラウザ

古い WebKit と、JSPI の無いブラウザでは使えない。
どの版から使えるかは、この調査では確かめていない。
その環境では、埋め込む側が `Host` の Wasm を使い、今と同じ深さで止まる。

### 一般のコードに役立つか

リストの畳み込みと、正格でない蓄積は、Haskell で最もよく使う書きかたである。
golem と peg-hs に限らず、ブラウザで動く Haskell のプログラムで、サンクが深く連なるものの全てに効く。
`force` は mimoid の共通の部品なので、サンクを使うほかの言語にも効く。

## 参考文献

- [WebAssembly JavaScript Promise Integration の提案](https://github.com/WebAssembly/js-promise-integration)
- [ADR 0157](0157-reduce-deep-thunk-force-stack-depth.md)
- [ADR 0160](0160-iterative-non-tail-force-continuation-stack.md)
- [ADR 0182](0182-run-haskell-on-large-stacks.md)
- [ADR 0193](0193-report-exceptions-that-leave-library-functions.md)
- [ADR 0237](0237-keep-tail-calls-through-closures.md)
- [ADR 0295](0295-lower-haskell-boolean-operators-to-branches.md)
