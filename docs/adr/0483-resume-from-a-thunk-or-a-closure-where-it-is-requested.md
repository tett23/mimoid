# ADR 0483: 節のサンクとクロージャの中の `resume` を、要求した場所で再開する

Status: accepted-pending

## 文脈

mCore の `Resume` は、`handle` の節の中でだけ意味を持つ。
節は、`Resume` を含む式を、サンクやクロージャに入れて別の関数へ渡せる。
emet の次のプログラムでは、節が `resume 3` を、遅延評価する引数 `a` に渡す。

```haskell
effect Src { get :: Int -> Int }
effect Pick { pick :: Int -> Int }

late :: Int -> Int -> Int
late (lazy a) b = b > 100 ? a + 0 : b + 0

g :: Int -> <Src, Pick> Int
g x = handle (perform Src.get 1 + perform Pick.pick 1) with { Src.get a -> late (resume 3) 9 }

pub main :: Int
main = handle (handle g 1 with { Pick.pick q -> 77 }) with { Src.get b -> resume 55 }
```

`late` は `a` を使わないので、正しい結果は 9 である。
emet の評価器は 9 を返す。
しかし、mimoid がコンパイルしたプログラムは 77 を返す。
`a` を要求していないのに継続を再開し、その中の `Pick.pick` を起こすためである。

この誤りは、値を黙って変える。
[ADR 0472](0472-evaluate-effectful-thunks-where-they-are-requested.md) は、操作を起こしうるサンクを、要求した場所で評価すると決めた。
しかし、`resume` するサンクは対象に入れていない。
そのため、`where` の束縛 `n` が起こした操作の節で `late (resume 3) n` を評価すると、循環で止まらずに 3 を返す。

クロージャの中の `resume` にも制限がある。
`call (\y -> resume y) 4` のように、`resume` を呼ぶクロージャを関数へ渡すと、多くの形でコンパイルエラーになる。

この ADR は、節のサンクとクロージャの中の `resume` を、要求または呼び出しのときに再開する方法を決める。

## 用語

| 語 | 意味 |
| --- | --- |
| 節 | `handle` が一つの操作を受ける分岐 |
| 作用サンク | 評価が操作を起こしうるサンク（[ADR 0472](0472-evaluate-effectful-thunks-where-they-are-requested.md)） |
| 再開の値 | 節の継続を再開するクロージャ。この ADR で足す |
| 再開しうる値 | 再開の値と、それを捕まえたサンク、クロージャ、データ |
| 中断した評価 | 途中で操作を起こし、残りが継続の中にある、作用サンクの評価 |
| 中断しうる関数 | 操作を起こすと、残りの計算を `__EffYield` に入れて戻る形に変換した関数（[ADR 0477](0477-stop-an-effectful-thunk-only-when-it-performs-outside-its-handlers.md)） |

## 調査した事項

[`202dd4e7`](https://github.com/tett23/mimoid/commit/202dd4e7)（[ADR 0472](0472-evaluate-effectful-thunks-where-they-are-requested.md) と [ADR 0477](0477-stop-an-effectful-thunk-only-when-it-performs-outside-its-handlers.md) の実装）の上で原因を調べ、案 B を試作して比べた。
「変更前」は `202dd4e7`、「試作」はその上の試作を指す。

### 原因

誤りは、mCore のエフェクトの下ろし `bounce_transform_expr` にある（`crates/mimoid-ir/src/mcore/effects.rs`）。
この関数は、`LetThunk` の値が中断しうるとき、`bind_bounce` で値を先に評価する。
`Resume` は、この時点で `handle` の関数の呼び出しに変わっているので、中断しうる式になる。

この動きは、[ADR 0472](0472-evaluate-effectful-thunks-where-they-are-requested.md) の前からある。
「文脈」のプログラムは、[`4a185a25`](https://github.com/tett23/mimoid/commit/4a185a25)、[`b23b0fa8`](https://github.com/tett23/mimoid/commit/b23b0fa8)、`202dd4e7` のどれでも 77 を返した。

クロージャの制限は、`Resume` が別の関数に移ることによる。
emet は `\y -> resume y` を、本体に `Resume` を持つトップレベルの関数と、それを指す `Closure` に下ろす。
`Resume` を置き換える処理は節の本体だけを見るので、`Resume` が mSSA まで残り、`unlowered algebraic effect handle/resume reached mSSA` で止まる。

### 評価器との比較

emet の評価器と、コンパイルしたプログラムの結果を比べた。
評価器は、[emet ADR 0190](https://github.com/tett23/emet/blob/main/docs/adr/0190-judge-a-cycle-by-what-can-still-resume.md) を実装した版である。
コンパイルは、ネイティブと wasm32-wasip1、最適化の有無の四つの組み合わせで行い、四つとも評価器と同じときだけ一致と数えた。

| 形の組 | 個数 | 変更前の一致 | 試作の一致 |
| --- | --- | --- | --- |
| サンクの中の `resume` | 42 | 22 | 38 |
| クロージャの中の `resume` | 21 | 0 | 21 |
| 両方の混ざった形とデータを返す形 | 12 | 3 | 11 |
| emet の `tests/adr0190.rs` の形 | 25 | 14 | 20 |

主な形の結果は次のとおりである。
どの行も、変更前と試作のそれぞれで、四つの組み合わせの結果が同じだった。
`n` は `where` の束縛 `n = perform Src.get 1` で、節は `n + 1` の評価が起こした `Src.get` を受ける。
外側の節は `Src.get` に 55 を返す。
`x` は `g` の引数で、値は 1 である。
`late` は「文脈」の関数で、`call f a` は `f a` を返す。

| 節 | 評価器 | 変更前 | 試作 |
| --- | --- | --- | --- |
| `late (resume 3) n` | `E04102` | 3 | `E04102` |
| `late (resume 3) 9 + n` | 64 | 12 | 64 |
| `late (resume n) 101` | `E04102` | コンパイルエラー | `E04102` |
| `late (resume 3) 101 + n` | 7 | 7 | 7 |
| `sum (map (\i -> i > 1 ? resume i : 5) [1, 2]) + n` | 10 | コンパイルエラー | 10 |
| `when n (\y -> resume y)` | `E04102` | コンパイルエラー | `E04102` |
| `call (\y -> x > 5 ? resume y : n + 0) 1` | 55 | コンパイルエラー | `E04102` |

`E04102` は、評価中の束縛を要求した循環の停止である。
mimoid では、実行時エラー `ERR_CYCLIC_THUNK` に当たる。
`when c f` は、`c` が正なら `f 4` を、そうでなければ 8 を返す関数である。

試作が評価器と一致しない 10 個は、次の三つに分かれる。

- 外側の節が `resume 1 + resume 2` のように二度再開する 7 個。コンパイルエラーになる。サンクもクロージャも使わない `handle (perform Src.get 1 + 1) with { Src.get a -> resume 1 + resume 2 }` も、変更前から同じエラーになる。
- emet が、値としての `resume` を `Resume(())` に下ろす 2 個（`drops resume` と `keeps resume`）。比較に使った `.mcor` を作った emet の誤りである。`\y -> resume y` に下ろすように直した emet の開発中の版では、`call resume 4`、`both resume`、`drops resume + n` が評価器と一致した。
- クロージャの本体が、`resume` しない枝で `n` を要求する 1 個（表の最後の行）。

最後の 1 個は、変更前もコンパイルエラーであり、試作は黙って誤った値を返さずに止まる。
試作が評価器と違う値を返したか異常終了したのは、emet の誤りによる 2 個だけである。

### 変わらないもの

`resume` をサンクやクロージャに入れないプログラムの出力は、変わらなかった。

- Haskell、OCaml、Koka、Scala 3、F# の 281 個と Idris 2 の 101 個の実行ファイルは、`b23b0fa8`（[ADR 0472](0472-evaluate-effectful-thunks-where-they-are-requested.md) の前の main）が作るものとバイト単位で同じである。
- 作用サンクを使う emet の 78 個のプログラムは、四つの組み合わせの全てで、変更前と結果が同じである。
- `cargo test -p mimoid-ir -p mimoid` は 532 個とも通る。
- Koka の crate の試験は 301 個とも通る。

### 速さ

節のサンクが `resume` するプログラムは、遅くなる。
`handle` を 10 万回動かすループの、全体の命令数を測った。

| 節 | 変更前 | 試作 | 比 |
| --- | --- | --- | --- |
| `late (resume 3) 101`（サンクを使う） | 59.4 M | 452.5 M | 7.6 |
| `late (resume 3) 9`（サンクを使わない） | 45.1 M | 256.3 M | 5.7 |
| `late 9 (resume 3)`（遅延しない引数） | 37.6 M | 37.3 M | 1.0 |
| `1 + resume 3` | 29.1 M | 30.2 M | 1.0 |

増えた分は、1 回の `handle` につき約 2,100 から 3,900 命令である。
最大の常駐メモリは 1.7 MB ほどで変わらず、ループの回数だけ増える漏れは無い。

`resume` をサンクに入れない作用サンクの速さは、変わらない。
[ADR 0472](0472-evaluate-effectful-thunks-where-they-are-requested.md) A3 の計測の二つのプログラムは、940.2 M と 125.1 M が、941.3 M と 124.2 M になった。

コンパイルの命令数は、作用サンクの多い入力で 0.7%、作用サンクの無い大きい入力で 1.6% 増えた。

### 変更の大きさ

試作は、`crates/mimoid-ir/src/mcore/` の 4 個のファイルで、456 行を足し、39 行を消した。
サンクだけを扱う段階では、293 行を足し、37 行を消した。
差の約 160 行が、クロージャの分である。
どちらの行数も、試験を含まない。

## 比べた案

### 案 A: サンクの中の `resume` だけを扱う

黙って値を変える誤りは、この案で直る。
しかし、emet が値としての `resume` を `\y -> resume y` に下ろすと、`drops resume` のような形は、最適化の有無や渡し方によってコンパイルエラーになる。

### 案 B: サンクとクロージャの両方を扱う（採る）

案 A の仕組みをそのまま使い、約 160 行を足す。
クロージャの 21 個の形は、変更前はどれも四つの組み合わせのどこかでコンパイルエラーになった。
この案では、21 個とも評価器と一致する。

### 案 C: サンクの中の `resume` をコンパイルエラーにする

変更は最も小さく、黙って誤った値は返さない。
しかし、`late (resume 3) 101` のような、今は正しく動くプログラムもコンパイルできなくなる。

### 案 D: 継続が残っているかを、実行時に調べる

emet の評価器は、循環かどうかを決めるときに、残りの仕事から届く値を全てたどる。
mimoid で同じ判定をするには、機械語のスタックに残る値をたどる仕組みが要る。
今の mimoid は参照カウントで領域を管理し、その仕組みを持たない。
試作が静的な判定のために評価器と食い違ったのは 1 個だけなので、見合わない。

### 案 E: 見送る

`resume` をサンクに入れるプログラムは珍しいと考えられる（推測）。
見送ると、そのプログラムは黙って誤った値を返し続ける。

## 実装すること

案 B を採る。
処理は、[ADR 0472](0472-evaluate-effectful-thunks-where-they-are-requested.md) の変換 `lower_effect_thunks` の初めに置く。

### 再開の値を作る

節のサンクかクロージャの中に、その節の `Resume` があるとき、節を次のように書き換える。
`Resume` は、`handle` の入れ子のうち、それを囲む最も近い節のものとする。

1. 節の種類を `HandlerKind::CaptureCont` にし、継続を受ける引数を足す。
2. 節の初めで、その引数を捕まえる再開の値を作る。再開の値の関数は、節ごとに一つ作る。
3. サンクの中の `Resume(v)` を、再開の値の呼び出しに置き換える。サンクは、`cycle_mode` が `Blackhole` か `BlackholeAt` の `LetThunk` と `LetRec` の束縛とする。
4. 本体に `Resume` を持つ関数は、節ごとに写しを作る。写しは再開の値を最初の引数で受け、`Resume` をその呼び出しに置き換える。クロージャは写しを指し、再開の値を捕まえる。クロージャの中のクロージャも同じに扱う。
5. 節の本体に直接ある `Resume` は変えない。

再開の値を呼ぶサンクは、作用サンクとして扱う。
評価、結果の共有、循環の停止は、[ADR 0472](0472-evaluate-effectful-thunks-where-they-are-requested.md) の決まりに従う。

### 中断した評価を捨てる場所

[ADR 0472](0472-evaluate-effectful-thunks-where-they-are-requested.md) は、節の経路に `Resume` が残っていない最初の点で、中断した評価を捨てる。
この ADR は、「残っていない」の条件に、再開しうる値も残っていないことを足す。

- 変数は、束縛する式が再開しうる値を含むとき、再開しうる値とみなす。ただし、整数の演算と比較の結果は数と真偽値なので、除く。
- 再開しうる値を関数に渡すときは、その呼び出しが終わるまで、まだ再開しうるとみなす。
- 呼ばれる関数の本体が使わない引数に渡すサンクとクロージャは、渡す前に消す。

もとから `CaptureCont` の節は、今と同じく、節の初めで捨てる。

### 結果を包まずに返す

`CaptureCont` の節を持つ `handle` が、中断しない関数の、どの `handle` の中でもない所にあるときは、結果の `__EffDone` を外してから返す。
今は `__EffDone` のまま返す。
この直しを入れる前の試作では、9 を出力するはずのプログラムが 19 を出力した。

### 文書

`docs/specifications.md` の作用サンクの項に、上の決まりを書く。

## 実装しないこと

- 一つの節が二度再開するときのコンパイルエラーは、直さない。この ADR の前からある別の制限である。
- クロージャの本体の、`resume` しない枝を見分けない。その枝で評価中の束縛を要求すると、循環で止まる。
- emet が `resume` を値として下ろす誤りは、emet の側で直す。

## 型とデータ構造

mCore の型と、`.mcor` の形式は変えない。

足すものは、コンパイラの中で作る名前だけである。

| 名前 | 中身 |
| --- | --- |
| `__et_raw_<番号>` | 節が受ける継続（`__EffRawCtx`） |
| `__et_kont_<番号>` | 再開の値 |
| `__et_resumption_<番号>` | 再開の値の関数。継続を取り出して呼ぶ |
| `<関数>__et_<番号>` | `Resume` を持つ関数の、節ごとの写し |

## 不変条件

- I1: サンクの中の `resume` は、そのサンクを要求したときに、一度だけ再開する。要求しなければ再開しない。
- I2: クロージャの中の `resume` は、そのクロージャを呼ぶたびに再開する。
- I3: 節の残りに再開しうる値がある間に、中断した評価の束縛を要求すると、`ERR_CYCLIC_THUNK` で止まる。
- I4: 節の残りに `Resume` も再開しうる値も無い所で、中断した評価の束縛を要求すると、最初から評価する。
- I5: サンクとクロージャの中の `Resume` も、もとからの `CaptureCont` の節も無いプログラムの出力は、変更の前とバイト単位で同じである。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 「文脈」のプログラム（サンクを要求しない） | 9 | I1 |
| `twice (resume 3) 101`（同じサンクを二度要求する。本体は `perform Src.get 1 + 1`） | 8 | I1 |
| `both (\y -> resume y)`（クロージャを二度呼ぶ。本体は同じ） | 7 | I2 |
| `call (\y -> call (\z -> resume (z + y)) 2) 4`（クロージャの中のクロージャ。本体は同じ） | 7 | I2 |
| `late (resume 3) n` | `ERR_CYCLIC_THUNK` | I3 |
| `late (resume 3) 9 + n` | 64 | I1, I4 |
| `drops (\y -> resume y) + n`（`drops k = 7`） | 62 | I4 |
| `handle` の無いプログラム | 変更の前と同じ | I5 |

`twice (lazy a) b` は、`b` が 100 を超えるとき `a + a` を返す。
`both f` は `f 2 + f 3` を返す。

## 受けいれ条件

- A1: 下の試験が、ネイティブと wasm32-wasip1、最適化の有無の四つの組み合わせで通る。
- A2: `cargo test -p mimoid-ir -p mimoid` と、`languages` の 8 個の crate の試験が通る。
- A3: 「変わらないもの」の 281 個と 101 個の実行ファイルが、変更の前とバイト単位で同じである。

## テスト設計

`tests/resume_in_thunks_adr0483.rs` に置く。
期待する値は、emet の評価器で求めて書く。

| 対象 | 試験 |
| --- | --- |
| I1 | `adr0483_i1_a_thunk_resumes_once_when_requested` |
| I2 | `adr0483_i2_a_closure_resumes_at_each_call` |
| I3 | `adr0483_i3_a_request_before_a_possible_resume_is_a_cycle` |
| I4 | `adr0483_i4_a_request_after_the_last_resume_starts_again` |
| I5 | `adr0483_i5_programs_without_such_a_resume_are_unchanged` |

I5 の試験は、`resume` をサンクにもクロージャにも入れないプログラムの `CoreProgram` を、書き換えが変えないことを確かめる。
A3 は、二つの版のコンパイラで同じ `.mcor` をコンパイルして比べる。

作ったセルとクロージャを放すことは、[ADR 0472](0472-evaluate-effectful-thunks-where-they-are-requested.md) の試験と同じく、繰り返し呼んだ後のヒープの大きさで確かめる。
この試験は I1 と I2 の試験の中に置く。

## トレードオフ

- 節のサンクが `resume` するプログラムは、`handle` の部分が 6 倍から 8 倍ほど遅くなる。今の速さは、要求の前に再開する誤った順序によるものである。
- 再開しうる値をデータに入れて返す関数を呼ぶと、そのデータを使う間は再開しうるとみなす。評価器より多くのプログラムが循環で止まりうる。
- 遅延する引数を `Force` せずに返す関数では、正しい値が実行時エラーに変わる形がある。`late` の本体を `b > 100 ? a : b`、`handle` の中の式を `perform Src.get 1 + 1` とし、節を `late (resume 3) (perform Src.get 5)`、外側の節の答えを 155 とすると、変更前は 4 を返し、試作は `integer out of 64-bit range` で止まる。emet が、`late` の結果を `main` で `Force` しないためである。エフェクトの無い `late (sum (map (\i -> i + 1) [1, 2])) 101` も、同じ理由で、変更前から 0 を返す。emet がこの版へ上げる前に、emet の側で直す必要がある。

## 参考文献

- [ADR 0472: エフェクトを起こすサンクを、要求した場所で評価する](0472-evaluate-effectful-thunks-where-they-are-requested.md)
- [ADR 0477: 作用サンクは、ハンドラの外で実際に操作を起こしたときだけ止める](0477-stop-an-effectful-thunk-only-when-it-performs-outside-its-handlers.md)
- [emet ADR 0190: 中断した束縛の要求を、この先で再開しうるかで循環と判定する](https://github.com/tett23/emet/blob/main/docs/adr/0190-judge-a-cycle-by-what-can-still-resume.md)
