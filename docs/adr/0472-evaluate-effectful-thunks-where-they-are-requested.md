# ADR 0472: エフェクトを起こすサンクを、要求した場所で評価する

Status: accepted-pending

## 文脈

サンクは、要求されたときに一度だけ評価し、結果を覚える値である。
フロントエンドは、`CycleMode` が `Blackhole` か `BlackholeAt` の `LetThunk` でサンクを作り、`Force` で要求する。

しかし、mimoid は、値が `perform` を使うサンクを、要求より前に評価する。
次の emet のプログラムの `g 1` は、`n` を使わないので 8 になるはずである。
今の mimoid は 3 を返す。

```haskell
g :: Int -> <Src> Int
g x = 1 + (x > 0 ? 7 : n) + (x > 0 ? 0 : n)
  where { n = perform Src.get 1 }

pub main :: Int
main = handle g 1 with { Src.get _ -> 3 }
```

コンパイルが止まるプログラムと、実行が異常終了するプログラムもある（「今の動き」）。

emet は、`where` の 0 引数の束縛を、コンパイルしたコードでも使うときに一度だけ評価すると決めた（[emet ADR 0189](https://github.com/tett23/emet/blob/main/docs/adr/0189-evaluate-where-bindings-when-requested-in-compiled-code.md)）。
emet は束縛をサンクにして渡すが、`perform` を使う束縛は、mimoid を直さないと正しく動かない。
この ADR は、mimoid の直し方を決める。

関連する [ADR 0473](0473-treat-a-force-as-an-operation-that-may-stop.md) は、要求が最適化で消える不具合を扱う。
二つの決定は独立で、どちらを先に実装してもよい。

## 用語

[ADR 0232](0232-run-nested-effect-handlers-correctly.md) の用語のうち、次を使う。

- 節: `handle` が一つの操作を受けたときに動かす式。
- 返す経路: 関数が `__EffDone`（値）か `__EffYield`（起こした操作と、その後の計算）を返す下げかた（`bounce_transform_expr`）。
- 表の経路: 節の関数を並べた引数を渡し、`perform` をその呼び出しに変える下げかた。

この ADR は、次の語を足す。

- 作用サンク: 評価が、`perform` を直接か、呼んだ関数かほかの作用サンクを通して起こしうるサンク。
- 中断: 作用サンクの評価の途中で操作が起き、その後の計算が節に渡った状態。

## 調査した事項

2027-01-01 に aarch64-apple-darwin で調べた。
main は `4df3f8ee` で、行番号はこの版のものである。
emet が固定している `fb775e01` でも同じ所に原因があり、`fb775e01` でも main でも、試作の前の結果と後の結果は同じだった。
入力は、emet `e28b64a` に [emet ADR 0189](https://github.com/tett23/emet/blob/main/docs/adr/0189-evaluate-where-bindings-when-requested-in-compiled-code.md) の試作を当てて作った `.mcor` である。
正しい値は、`cc2` を除き、emet の main `e8b091a` の木構造の評価器（`emet test`）の結果である。

### 原因

不具合の元は、`crates/mimoid-ir/src/mcore/effects.rs` の三か所にある。

1. `bounce_transform_expr` は、値が操作を起こす `LetThunk` を、`Let` と同じに扱う（6746 行から 6749 行）。値を先に計算し、本体を「その後の計算」にする。
2. 同じ関数は、`LetRec` の束縛の値をどれも `__EffDone` か `__EffYield` に変える（6722 行から 6732 行）。ラムダの束縛も `__EffDone` に包まれ、呼び出しがその箱を関数として呼ぶ。
3. 表の経路と、`handle` が一つの関数で閉じる経路は、サンクの値の中の `perform` をそのまま残す。サンクは後で別の関数（`__mimoid_thunk_N`）になり、そこに残った `perform` が誤りになる。

### 今の動き

次の二つの表の各行を、ネイティブと wasm（`wasm32-wasip1`、wasmtime 50.0.1）を、最適化の有無の両方で動かした。
`recmix` の止まり方のほかは、四つの結果は各行で同じだった。
太字は、正しい値と違う結果である。
「誤り」は `unhandled algebraic effect operation` のコンパイルエラーである。
`E04102` は、評価中のサンクをもう一度要求したときの、循環の停止である。
一つ目の表に無いプログラムは、「調査のプログラム」の節に置く。

一つ目の表の `g` は、どれも `where { n = perform Src.get 1 }` を持つ。

| 名前 | `g x` の本体 | 呼び出しと節 | 正しい値 | 今 |
| --- | --- | --- | --- | --- |
| `f` | `x > 5 ? n : (x > 0 ? 7 : n * 2)` | `g 1`、`Src.get _ -> 3` | 7 | 7 |
| `g` | `1 + (x > 0 ? 7 : n) + (x > 0 ? 0 : n)` | `g 1`、`Src.get _ -> 3` | 8 | **3** |
| `gcount` | 同上 | `g 0`、`Src.get _ -> 1000 + resume 50` | 1101 | 1101 |
| `h` | `handle (n + 1) with { Src.get a -> resume 50 }` | `1 + g 1`、`Src.get a -> resume 5` | 52 | **7** |
| `hgen` | `handle (n + 1) with { Src.get a -> 1000 + resume 50 }` | `1 + g 1`、`Src.get a -> 100 + resume 5` | 1052 | **107** |
| `order` | `perform Pick.pick 0 + (x > 0 ? n : 0) + (x > 1 ? n : 0)` | `g 1`、`Src.get _ -> 3`、`Pick.pick _ -> 7` | 7 | **3** |
| `clauseafter` | `handle (n + 1) with { Src.get a -> n + 2 }` | `g 1`、`Src.get a -> resume 55` | 57 | **56** |
| `condcont` | `handle (n + 1) with { Src.get a -> x > 0 ? n : 1 + resume 2 }` | 同上 | 55 | **56** |
| `cc2` | `handle (n + 1) with { Src.get a -> sel (x > 0 ? n : resume 2) }`（`sel` は恒等関数） | 同上 | 55（評価器は E04102） | **56** |
| `cc3` | `handle (n + 1) with { Src.get a -> n + (x > 0 ? 1 : resume 2) }` | 同上 | E04102 | **56** |
| `trclause` | `handle (n + 1) with { Src.get a -> resume n }` | 同上 | E04102 | **56** |

ほかの形は、次のとおりである。

| 名前 | 形 | 正しい値 | 今 |
| --- | --- | --- | --- |
| `fn` | `where` の関数が `n` を二度要求する | 1150 | 1150 |
| `fnunused` | 同じ関数が `n` を要求しない | 150 | **1150** |
| `recmix` | 循環する束縛、ラムダ、作用サンクが一つの組になる | 1153 | **異常終了** |
| `lazyfield` | リストの要素にしたサンクを二度要求する | 1151 | 1151 |
| `suspended` | 節の中で、中断したサンクを別の `handle` の下で要求し、その後で再開する | E04102 | **誤り** |
| `dropgen` | 節が再開せずに終わり、別の `handle` の下でもう一度要求する | 1 | **誤り** |
| `tworel` | 二つ目の操作で捨て、もう一度要求する | 13 | **誤り** |
| `lazyexpr` | サンクを返すサンクの評価を捨て、もう一度要求する | 1 | **誤り** |
| `afterresume` | 再開が終わった後に、節の中で要求する | 8 | **誤り** |
| `argorder` | 足し算の前と後の被演算子が要求する | 1055 | **誤り** |
| `cycle2` | 評価が、自分を要求する関数を呼ぶ | E04102 | **誤り** |

[ADR 0473](0473-treat-a-force-as-an-operation-that-may-stop.md) の変更も入れた試作では、二つの表の全ての行が正しい値になった。
`cc2` だけは、評価器と違う。

木構造の評価器は、`E04102` を、評価の残りがまだ動きうる場合にだけ出す。
`cc3` では、節が `n` を要求した後に `resume` しうるので、`n` の評価の残りは生きている。
`condcont` では、選んだ枝が `resume` しないので、`n` の評価の残りは捨てられ、`n` を最初から評価する。
これは [emet ADR 0081](https://github.com/tett23/emet/blob/main/docs/adr/0081-release-busy-thunks-dropped-by-handlers.md) の決まりである。

`cc2` は、`condcont` と同じく、選んだ枝が `resume` しない。
emet `e28b64a` の評価器は 55 を返し、`e8b091a` の評価器は `E04102` を出す。
[emet ADR 0081](https://github.com/tett23/emet/blob/main/docs/adr/0081-release-busy-thunks-dropped-by-handlers.md) は、捕捉した継続への参照が残る間を「生きている」とし、参照カウントで判定する。
`e8b091a` では、関数の引数を待つフレーム（`Frame::AppArg`、emet の `src/eval.rs` の 9053 行）が、もう使わない環境と、その中の `resume` を持ち続ける。
この理由づけは、ソースから導いた推測である。

### 二度再開する節

mimoid は、一つの経路で二度再開する節をコンパイルエラーにする（[ADR 0232](0232-run-nested-effect-handlers-correctly.md) の「実装しないこと」、`is_valid_single_shot_handle`、303 行）。
このため、emet のプログラムでは、覚えた結果を再開ごとに分けるかどうかは、今は観測できない。

この検査だけを外した試作で、三つのプログラムを確かめた。
三つとも、木構造の評価器と同じ値になった。

| プログラム | 値 | 確かめたこと |
| --- | --- | --- |
| `multi` | 35 | 評価の途中を二度再開すると、二つの結果がそれぞれの再開の中で使われ、後の結果が残る |
| `multishare` | 1103 | 評価の前を二度再開すると、二度目の再開は、一度目が覚えた値を使う |
| `outerresume` | 2202 | 内側の節を通った中断を、外側の節が二度再開する |

### 速さ

作用サンクを持つ関数を呼ぶループを、ネイティブの既定のビルドで動かした。
命令の数は `proc_pid_rusage` の `ri_instructions` で測った。
どちらの版も同じ値を返した。

| プログラム | 今 | 試作 |
| --- | --- | --- |
| 二つの条件で使う作用サンク、末尾で再開する節、100 万回 | 0.62 G | 0.94 G |
| 同じ関数、一般の節、2 万回 | 78.6 M | 141.2 M |

今の版は、使わない回でも `perform` を起こしている。
最大の常駐メモリは、一行目がどちらも 1.7 MB で、二行目は 2.7 MB と 2.4 MB だった。

必ず使う束縛と、サンクを使わない `perform` のループでは、二つの版の実行ファイルはバイト単位で同じだった。

### 既存の試験

[ADR 0473](0473-treat-a-force-as-an-operation-that-may-stop.md) の変更も入れた試作で、`mimoid-ir` の試験 125 個と、エフェクト、サンク、例外、インライン展開を見るルートの試験 14 ファイルの 95 個を動かし、全て通った。
残りの試験は動かしていない。

### 作用サンクの無いプログラム

ほかの言語の入力で、二つの版の実行ファイルを比べた。
入力は、`languages/*/tests`、`benchmarks/koka-rc`、`scripts/bench-ocaml-compare` のプログラムと、手で書いた Haskell の 4 本の、合わせて 378 本である。
このうち 281 本（Haskell 151、Scala 3 55、F# 51、OCaml 15、Koka 9）を実行形式にでき、281 本とも、[ADR 0473](0473-treat-a-force-as-an-operation-that-may-stop.md) の変更も入れた試作の実行ファイルは、変更の前とバイト単位で同じだった。
残りの 69 本は、手元のフロントエンドが `.mcor` を作らず（原因は調べていない）、28 本は、C とつなぐ実行形式を要するので、変更の前でも作れない。

## 比べた案

| 案 | 利点 | 欠点 | 判断 |
| --- | --- | --- | --- |
| 1. 作用サンクを、状態を持つセルと、評価する関数に変える。この変換をエフェクトの下げの前に置く | `perform` が要求の場所に現れる。節の選びかたは、どの経路でも今の仕組みのままでよい | 要求のたびに関数を呼ぶ | 採る |
| 2. 実行時の `Force` が、中断を返せるようにする | 作用のないサンクと同じ表現になる | 三つのバックエンドの `Force` と、反復で評価する仕組み（[ADR 0160](0160-iterative-non-tail-force-continuation-stack.md)）を変える | 採らない |
| 3. 評価を、最初の要求の場所へ、コンパイル時に移す | 実行時の費用が無い | `1 + (x > 0 ? 7 : n) + (x > 0 ? 0 : n)` のように、最初の要求が実行時に決まる式を表せない | 採らない |
| 4. フロントエンドが、作用サンクを引数の無い関数にして渡す | mimoid を変えない | 二度使うと `perform` が二度起きる | 採らない |

案 1 では、中断の間のセルの扱いに三つの選びかたがある。

| 選びかた | `suspended`、`cc3`（正しくは `E04102`） | `dropgen`（正しくは 1） | 判断 |
| --- | --- | --- | --- |
| a. 中断の間も評価中のままにする | 正しい | `E04102` になる | 採らない |
| b. 中断したら、未評価に戻す | 最初から評価し、値を返す | 正しい | 採らない |
| c. 評価の残りを持つ者の数を数え、最後の一人がいなくなったら未評価に戻す | 正しい | 正しい | 採る |

a と b の結果は、状態の移り方から導いたもので、試作していない。

覚えた結果は、再開の間で共有する。
再開ごとに分けるには、再開のたびにセルを写し、その後の計算が持つ参照を置き換えることになる。
共有は、木構造の評価器と同じであり、作用のないサンクの今の動きとも同じである。

評価の残りが生きているかは、節の経路に `resume` が残っているかで決める。
参照カウントで決めると、答えが、フレームや最適化がどの変数を持ち続けるかに依る。
このため `cc2` は、評価器では循環として止まり、mimoid では 55 を返す。
評価器を合わせるかどうかは、emet が決める。

## 実装すること

`lower_algebraic_effects`（164 行）の初めに、作用サンクをなくす変換を置く。
作用サンクが無いプログラムは、この変換も、後の節の変更も受けない。

### 作用サンクを見つける

次の三つを、変わらなくなるまで求める。

- 操作を起こしうる関数。`Perform`、操作を起こしうる関数の呼び出し、作用サンクの要求のどれかを含むもの。操作を起こしうる関数がクロージャになるときは、クロージャの呼び出しも数える。
- 作用サンク。`Blackhole` か `BlackholeAt` の束縛のうち、値が上のどれかを含むか、値が作用サンクそのものであるもの。`LetRec` では、一つでも作用サンクがあれば、同じ組のサンクを全て作用サンクにする。
- 変数ごとの、入りうる作用サンクの集合。引数、捕捉、`Let` の別名を追う。データのフィールド、クロージャの引数、関数の結果を通ったものは、一つの共通の集合に入れる。

`StrictCycleError` の束縛は、今と同じく、束縛の場所で評価する。

### セルと、評価する関数

作用サンク `n` は、次の三つに変わる。

- 状態のセル。中身は「型とデータ構造」の `__EtTodo`、`__EtBusy`、`__EtDone` のどれかである。
- 評価する関数 `__et_eval_n`。引数は、同じ組のセルと、値が使う外の変数である。
- サンクの値。セルと外の変数を並べた `__EtThunk_n` で、別の関数やデータへ渡すときに使う。

`Force(n)` は、`n` が見える場所では、`__et_eval_n` の直接の呼び出しになる。
ほかの `Force(e)` は、`e` に作用サンクが入りうるときだけ、タグで `__et_eval_n` を選ぶ関数の呼び出しになる。
この関数は、即値のタグを読まない。
どの作用サンクでもない値には、今の `Force` を使う。

評価する関数は、状態を見て、次のように動く。

| 状態 | 動き |
| --- | --- |
| `__EtDone` | 覚えた値を返す |
| `__EtBusy` | 束縛の `OriginId` で、循環として止まる |
| `__EtTodo` | 人数 1 の `__EtBusy` にし、値を計算し、`__EtDone` にして返す |

値がサンクになる束縛（`n = lazy e`）は、そのサンクも要求してから覚える。

### 中断と、残りの計算を持つ者

返す経路で値の計算が `__EffYield` を返したときは、評価の途中であることを次のように保つ。

1. 中断すると、残りの計算が一人として残る。`__EffYield` に、中断したセルの札を足す。
2. 残りの計算を再開すると、人数を 1 増やす。値が求まると、人数によらず `__EtDone` にする。
3. 節がもう再開しないと決まった所で、札を放す。人数が 1 減り、0 になったセルは `__EtTodo` に戻る。

札を放す場所は、節の経路ごとに、`resume` がもう残っていない最初の点である。
`resume` の無い枝では、枝の初めに放す。
経路の最後の `resume` では、引数を計算した後、再開の前に放す。
再開は人数を 1 増やすので、残りの計算は移ったのと同じになり、末尾の呼び出しのままで済む。
`HandlerKind::CaptureCont` の節は、残りの計算が節より長く残りうるので、節の初めに放す。
この節では、中断したサンクを要求すると、循環ではなく、最初から評価する。

札は一度だけ放せる。
節が終わる前に外側の節へ操作が起きたときは、その `__EffYield` に、節がまだ放していない札も足す。
外側の節が残りの計算を捨てると、内側の中断も未評価に戻る。

計算が例外で抜けたときは、人数を 1 減らしてから例外を投げ直す。
これは、作用のないサンクを未評価へ巻き戻す今の動き（単一スレッドの wasm について `docs/specifications.md` の 1290 行に書いてある）に合わせるものである。
試作には入れていないので、実装で試験する（A1）。

表の経路と、`handle` が一つの関数で閉じる経路では、中断が起きない。
`perform` が節の関数の呼び出しになるので、節の中で評価中のサンクを要求すると、`__EtBusy` を見て止まる。

### 計算の順

作用サンクを持つプログラムでは、エフェクトの下げと CPS の変換が、後の被演算子を先に計算しないようにする。
`split_first_bounce_subexpr`（7312 行）と `split_first_cps_expr`（`tailrec.rs` の 1611 行）は、変換の要る被演算子を抜き出し、それより前の被演算子を、その後の計算に残す。
前の被演算子がサンクを要求すると、要求の順が入れ替わる。
はじめの試作では、`suspended` がこのために 0 を返した。

変換の最後に、要求、呼び出し、操作、停止のどれかを含みうる被演算子を、順に `Let` で束縛する。
そのような被演算子が一つだけなら、束縛しない。

### `LetRec`

この変換の後の `LetRec` には、操作を起こすサンクが無い。
`bounce_transform_expr` は、作用サンクを持つプログラムの `LetRec` の束縛の値を、変えずに残す。

### 文書

`docs/specifications.md` の「Algebraic Effect の分類低下と静的越境降下」の項目に、作用サンクの扱いを足す。

## 実装しないこと

- 一つの経路で二度再開する節を受け付けること。受け付ける ADR ができても、この ADR のセルは変えなくてよい。
- サンクを使わない式の計算の順。`handle (div 1 0 + perform Src.get 1) with { Src.get _ -> 3 }` は、木構造の評価器では 0 除算で止まり、main では 3 を返す。同じ所に原因があるが、全ての言語の出力が変わるので、別に決める。
- 作用のないサンクの表現と、実行時の `Force`。
- マルチスレッドで、別のスレッドが評価中の作用サンクを待つこと。emet の並行の実行は、作用サンクをスレッドの間で渡さないと考えている（未確認）。

## 型とデータ構造

どれも mimoid の内部の構築子で、`.mcor` の形式は変わらない。

```text
状態のセル = Ref (__EtTodo | __EtBusy { holders } | __EtDone { val })
サンクの値 = __EtThunk_n { cells.., captures.. }
札         = Ref (__EtDone { cell } | __EtTodo)          -- __EtTodo は、放した後
札の列     = __EtNil | __EtCons { token, next }

__EffYield { op_id, args, cont }                          -- 作用サンクの無いプログラム
__EffYield { op_id, args, cont, busy: 札の列 }            -- 作用サンクのあるプログラム
```

操作の鍵を持つ形（[ADR 0456](0456-pass-effect-identity-separately-from-operation-names.md)）でも、`busy` は最後に足す。

## 不変条件

- I1: 要求しない作用サンクは、操作を起こさない。
- I2: 評価が終わった作用サンクは、次の要求で操作を起こさず、覚えた値を返す。
- I3: 作用サンクの `perform` は、要求した場所で有効な節が受ける。
- I4: 要求より前に書いた計算の操作と停止は、作用サンクの操作より先に起きる。
- I5: 評価の残りが今動いているか、これから再開されうる作用サンクを要求すると、`ERR_CYCLIC_THUNK` で止まる。`HandlerKind::CaptureCont` の節が中断したものを除く。
- I6: 評価の残りが全て捨てられた作用サンクを要求すると、最初から評価する。
- I7: 一つの作用サンクが覚える結果は、再開の間で共有される。
- I8: 作用サンクの無いプログラムの出力は、変更の前とバイト単位で同じである。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `f`、`g`、`fnunused`（要求しない） | 操作が起きない | I1 |
| `gcount`、`fn`（二度以上要求する） | 操作は一度 | I2 |
| `lazyfield`（リストの要素にしたサンクと、即値の要素） | 即値はそのまま、サンクは一度だけ評価する | I2 |
| `h`、`hgen`（内側の `handle` の中で初めて要求する） | 内側の節が受ける | I3 |
| `order`（先に別の操作がある） | 先の操作の節の値 | I4 |
| `argorder`（前の被演算子と後の被演算子が、同じサンクを要求する） | 前の被演算子が評価する | I4 |
| `suspended`、`cc3`、`trclause`、`cycle2` | 循環で止まる | I5 |
| `dropgen`、`clauseafter`、`condcont`、`cc2`、`tworel`、`lazyexpr` | 最初から評価する | I6 |
| `afterresume`（再開の後に要求する） | 覚えた値 | I2, I7 |
| `recmix`（循環する束縛、ラムダ、作用サンクの組） | 1153 | I1, I2 |
| 評価の途中の例外を受けた後の要求 | 最初から評価する | I6 |
| サンクの無い `perform` のループ、`perform` の無いサンク | 出力が同じ | I8 |

## 受けいれ条件

- A1: 「不変条件」の表の行が、最適化の有無、ネイティブ、`wasm32-wasip1` で、期待どおりになる。
- A2: 既存の試験が、期待値を変えずに通る。
- A3: 「速さ」の表の二つのプログラムの命令の数が、試作の値の 1.1 倍以下である。実装のときに一度だけ確かめ、結果をプルリクエストに書く。
- A4: emet がこの版へ上げたときに、[emet ADR 0189](https://github.com/tett23/emet/blob/main/docs/adr/0189-evaluate-where-bindings-when-requested-in-compiled-code.md) A1 のエフェクトの行が通る。

## テスト設計

`tests/effectful_thunks_adr0472.rs` に、次の試験を置く。
入力は手組みの `mcore-ir` とし、「調査のプログラム」の形を写す。

- `adr0472_i1_i2_i3_i4_requests_perform_once_in_place`
- `adr0472_i5_a_live_evaluation_is_a_cycle`
- `adr0472_i6_a_dropped_evaluation_starts_again`
- `adr0472_i6_an_exception_restores_the_thunk`
- `adr0472_i7_resumptions_share_the_result`: `afterresume` と、`CaptureCont` の節で二度再開する形で確かめる。
- `adr0472_i8_programs_without_effectful_thunks_are_unchanged`: 作用サンクの変換が、`CoreProgram` を変えないことを確かめる。
- `adr0472_a1_backends_agree`

## トレードオフ

作用サンクの要求は、関数の呼び出しと、セルの確保と更新の費用を払う。
計測した二つの形では、命令が 1.5 倍と 1.8 倍になる。
今の値が誤っているので、この費用は避けられない。
必ず最初に使う束縛は、フロントエンドが `Let` にすれば、費用を払わない。

`E04102` を、評価の残りが生きている場合にだけ出すために、`__EffYield` に一つの欄と、札の処理が要る。
b の選びかたにすれば、この二つは要らない。
しかし、循環を持つ同じプログラムが、評価器では止まり、ネイティブでは値を返すことになる。

覚えた値が、自分のセルを持つクロージャを含むと、参照の循環ができる。
セルは `Ref` なので、[ADR 0209](0209-reclaim-cyclic-lazy-values.md) の回収の対象になるかを、実装のときに確かめる（未確認）。

試作は、プログラムの全ての変数の名前を一つずつにしてから解析する。
作用サンクが無いと分かったときは、元のプログラムに戻す。
コンパイルの時間への影響は測っていない。

## 調査のプログラム

どのプログラムにも、次の宣言を付ける。

```haskell
effect Src { get :: Int -> Int }
effect Pick { pick :: Int -> Int }
effect Abort { abort :: String -> a }
```

`fn`:

```haskell
g :: Int -> <Src> Int
g x = sel 1 + sel 2 + sel 3
  where {
    n = perform Src.get 1
    sel :: Int -> <Src> Int
    sel j = j > 1 ? n : 50
  }
pub main :: Int
main = handle g 0 with { Src.get _ -> 1000 + resume 50 }
```

`fnunused`:

```haskell
g :: Int -> <Src> Int
g x = sel 0 + sel 1 + sel 0
  where {
    n = perform Src.get 1
    sel :: Int -> <Src> Int
    sel j = j > 1 ? n : 50
  }
pub main :: Int
main = handle g 0 with { Src.get _ -> 1000 + resume 50 }
```

`recmix`:

```haskell
g :: Int -> <Src> Int
g x = (x > 0 ? c : 0) + n + p + k 1 + n
  where {
    c = f0 0 > 3 ? c : 2
    p = div 2 2
    k = \j -> n + j
    n = perform Src.get 1
    f0 :: Int -> Int
    f0 z = z
  }
pub main :: Int
main = handle g 0 with { Src.get _ -> 1001 + resume 50 }
```

`lazyfield`:

```haskell
hd :: List Int -> <Src> Int
hd (a : _) = a
hd _ = 0
snd2 :: List Int -> <Src> Int
snd2 (_ : b : _) = b
snd2 _ = 0
g :: Int -> <Src> Int
g x = hd xs + snd2 xs + snd2 xs
  where {
    n = perform Src.get 1
    xs = [51, lazy n]
  }
pub main :: Int
main = handle g 0 with { Src.get _ -> 1000 + resume 50 }
```

`suspended`:

```haskell
pub main :: Int
main = handle x with {
    return v -> v
    Src.get _ -> (handle x with {
        return v -> v
        Src.get _ -> resume 3
      }) + resume 0
  }
  where {
    x :: <Src> Int
    x = perform Src.get 1
  }
```

`dropgen`:

```haskell
pub main :: Int
main = (handle x with {
    return v -> v
    abort _ -> False ? resume 5 : 0
  }) + (handle x with {
    return v -> v
    abort _ -> False ? resume 7 : 1
  })
  where {
    x :: <Abort> Int
    x = perform abort "zero"
  }
```

`tworel`:

```haskell
g :: Int -> <Abort> Int
g x = (handle n with { Src.get a -> resume a
    Pick.pick _ -> 3 }) + (handle n with { Src.get a -> resume a
    Pick.pick b -> resume (b + 8) })
  where { n = perform Src.get 1 + perform Pick.pick 1 }
pub main :: Int
main = handle g 1 with { abort _ -> 0 }
```

`lazyexpr`:

```haskell
pub main :: Int
main = (handle x with {
    return v -> v
    abort _ -> 0
  }) + (handle x with {
    return v -> v
    abort _ -> 1
  })
  where {
    x = lazy (perform abort "zero")
  }
```

`afterresume`:

```haskell
pub main :: Int
main = handle x with {
    return v -> v
    Src.get _ -> resume 4 + (handle x with {
        return v -> v
        Src.get _ -> resume 3
      })
  }
  where {
    x :: <Src> Int
    x = perform Src.get 1
  }
```

`argorder`:

```haskell
pub main :: Int
main = handle (handle x with { Src.get _ -> 1000 + resume 3 } + perform Src.get 1 + x) with { Src.get _ -> resume 49 }
  where {
    x :: <Src> Int
    x = perform Src.get 1
  }
```

`cycle2`:

```haskell
pub main :: Int
main = handle x with { Src.get _ -> 1 + resume 1 }
  where {
    x :: <Src> Int
    x = perform Src.get 1 + g 0
    g :: Int -> <Src> Int
    g n = x + n
  }
```

`multi`:

```haskell
pub main :: Int
main = (handle x with {
    return v -> v
    Src.get _ -> resume 1 + resume 2
  }) + (handle x with {
    return v -> v
    Src.get _ -> resume 100
  })
  where {
    x :: <Src> Int
    x = 10 + perform Src.get 1
  }
```

`multishare`:

```haskell
g :: Int -> <Src, Pick> Int
g x = perform Pick.pick 0 + n
  where { n = perform Src.get 1 }
pub main :: Int
main = handle g 1 with {
  Src.get _ -> 1000 + resume 50
  Pick.pick _ -> resume 1 + resume 2
}
```

`outerresume`:

```haskell
g :: Int -> <Src, Pick> Int
g x = n + n
  where { n = perform Src.get 1 + perform Pick.pick 1 }
pub main :: Int
main = handle (handle g 1 with { Src.get a -> 1000 + resume 5 }) with { Pick.pick a -> resume 1 + resume 90 }
```

## 参考文献

- [ADR 0012: 一般ハンドラの枝と動的なエフェクト](0012-general-handle-branches-and-dynamic-effects.md)
- [ADR 0019: 一般相互再帰（LetRec）と更新可能遅延サンク](0019-general-letrec-and-updatable-thunks.md)
- [ADR 0232: 入れ子のエフェクトハンドラを、書いたとおりに動かす](0232-run-nested-effect-handlers-correctly.md)
- [ADR 0456: 操作名と別のエフェクト同一性を mcore-ir で渡す](0456-pass-effect-identity-separately-from-operation-names.md)
- [emet ADR 0081](https://github.com/tett23/emet/blob/main/docs/adr/0081-release-busy-thunks-dropped-by-handlers.md)
- [emet ADR 0189](https://github.com/tett23/emet/blob/main/docs/adr/0189-evaluate-where-bindings-when-requested-in-compiled-code.md)
