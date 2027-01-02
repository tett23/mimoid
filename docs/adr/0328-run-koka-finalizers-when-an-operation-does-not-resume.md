# ADR 0328: Koka のハンドラーの値と節を下ろし、再開しないときにも後始末を走らせる

Status: superseded-pending {"depends":["docs/adr/0307-reject-unsupported-expressions-and-patterns.md"],"changes":[{"part":"通常 ctl 節での二度以上の再開を誤りにすること（2 節、4 節、実装しないこと）","by":["docs/adr/0408-allow-sequential-koka-resumption-in-ordinary-clauses.md"],"kind":"replace"}]}

## 文脈

Koka のハンドラーには、`with handler` のほかに、式の `handle(action) { … }` と、関数の値になる `handler { … }` がある。
節にも、操作のほかに、`return`、`val`、`initially`、`finally` がある。
`mimoid-koka` は、`with handler` と `with` の後の操作だけを下ろし、残りを誤りにする（[ADR 0307](0307-reject-unsupported-expressions-and-patterns.md)）。

後始末には、もう一つの問題がある。
操作の節が再開せずに抜けると、今の `mimoid-koka` は、途中にある `finally` の後始末を走らせない。
エラーにもならないので、プログラムは Koka と違う出力をして終わる。
[ADR 0065](0065-koka-int-finally-and-float-show-match-koka.md) は、この場合を範囲の外に置いた。

この ADR は、残った形の下ろしを足し、再開しないときの後始末を Koka と同じにする。

## 調査した事項

調査は 2026-12-25 に行った。
正しい結果は、Koka 3.2.9 で `koka -e` により実行した出力である。
今の結果は、`a7af6eda` の `mimoid-koka` を aarch64 の macOS で動かしたものである。

### 今の動き

| プログラム | Koka 3.2.9 | mimoid |
| --- | --- | --- |
| `handle({ask()}) { fun ask() 10 }` | 動く | `` unsupported expression `HandlerExpr` `` |
| `val h = handler { fun ask() 10 }` の後の `h{ ask() }` | 動く | 呼ぶ所で `` no overload of `h` `` |
| `with handler` の中の `finally` | 動く | `` unsupported expression `HandlerOpX` `` |
| `with val tag = "T"` | 動く | 使う所の、型の合わない誤り |
| `finally({println("fin")}) { stop() }`。`stop` は `final ctl` | 後始末をしてから `stopped` | `stopped` だけを書く |

koka-lang/koka の `test` と `samples` にある 784 ファイルで、これらの形を数えた。
式の `handle` は 149 か所、値の `handler` は 56 か所、`finally` と `initially` の節は 11 か所、`val` の節は 14 か所である。
この数は、文字列の検索による大まかなものである。

### 節の順序

次の表は、節を一つのハンドラーに書いて、順序を確かめた結果である。

| 場合 | 順序 |
| --- | --- |
| 普通に終わる | `initially(0)`、`val` の右辺、本体、`return` の節、`finally` の節 |
| `final ctl` の節で抜ける | 本体、操作の節、同じハンドラーの `finally` の節。`return` の節は走らない |
| 本体が例外で抜ける | 本体、`finally` の節。`return` の節は走らず、例外は外へ伝わる |
| `val` の右辺か `return` の節が例外を投げる | `finally` の節が走り、例外は外へ伝わる |
| `initially` の節が例外を投げる | `finally` の節は走らず、例外は外へ伝わる |

`val x = e` の `e` は、ハンドラーを置くときに一度だけ計算する。
`x` を何度読んでも、同じ値である。

ハンドラーの節は、そのハンドラーの外で動く。
`return` と `finally` の節から外の `ask` を呼ぶと、外のハンドラーが答えた。

`return` の節だけを持つ `handle` は、結果に節を当てる。
`finally` の節だけを持つ `with handler` は、Koka 3.2.9 では型の誤りになった。

### 再開しないときの後始末

操作から、それを扱うハンドラーまでの間にある `finally` を、途中の後始末と呼ぶ。
途中の後始末が走る時は、節の種類で違う。

| 節 | 動き |
| --- | --- |
| `final ctl` | 途中の後始末を内から外へ走らせた後に、節の本体を計算する |
| `ctl` が再開せずに終わる | 節の本体を計算した後に、途中の後始末を走らせる |
| `ctl` が、再開する前に例外を投げる | 途中の後始末を走らせた後に、その例外が外へ伝わる |
| `ctl` が一度再開する | 再開した先が終わるときに、途中の後始末が一度走る |
| `raw ctl` が再開せずに終わる | 途中の後始末は走らない |

途中に `try` があっても、`final ctl` で抜けることを、`try` は捕まえない。
途中の後始末が例外を投げると、残りの後始末を走らせた後に、その例外が外へ伝わる。
このとき、`final ctl` の節の本体は走らない。

再開した先で別の操作が再開せずに抜けると、その節の値は、初めの節の `resume` の値になる。
次のプログラムで確かめた。

```koka
effect amb
  ctl flip() : bool
  ctl stop( n : int ) : int

fun body() : <amb,console> int
  finally({ println("fin outer") })
    val b = flip()
    println("resumed " ++ b.show)
    finally({ println("fin inner") })
      val x = if b then stop(5) else 1
      println("not here")
      x

fun run() : console int
  with handler
    ctl flip()
      println("flip clause")
      val r : int = resume(True)
      println("after resume " ++ show(r:int))
      r + 1
    ctl stop(n)
      println("stop clause")
      n * 10
  body()

fun main()
  println(run())
```

Koka 3.2.9 の出力は、`flip clause`、`resumed True`、`stop clause`、`fin inner`、`fin outer`、`after resume 50`、`51` である。
今の mimoid の出力は、`fin inner` と `fin outer` の行が無いほかは、同じである。

### Koka の実装

Koka は、再開しないで終わった節の後に、残りの計算を「後始末だけをする」印とともに再開する。
`lib/std/core/hnd.kk` の `protect` と `finalize` が、この仕事をする。
残りの計算は、印を受けると、途中の `finally` を走らせながら抜ける。

同じ方法を、今の mimoid でも書けることを確かめた。
上のプログラムで、操作の結果を次の型にし、`Unwind` を受けた所で例外を投げ、`resume` とハンドラーの外でその例外を捕まえるように書き換えた。

```koka
type res<a>
  Resumed( value : a )
  Unwind( tag : int )
```

書き換えたプログラムを今の mimoid でネイティブに下ろすと、出力は Koka の七行と全て同じになった。
`resume` を囲む捕まえを省くと、`after resume 50` と `51` の代わりに `50` を書いたので、この捕まえは要る。

同じハンドラーを再帰で三重に置き、最も内側の本体で抜けると、内側から順に、それぞれのハンドラーが自分の本体の操作だけを受け取った。

## 実装すること

### 1. ハンドラーの値と式

`handler { 節 }` は、`fn(action) { with handler { 節 }; action() }` に下ろす。
`handle(action) { 節 }` は、その関数を `action` に当てた結果に下ろす。
型検査も、`handler` の式に、`action` を受ける関数の型を付ける。

`handler` の値は、最上位の `val` にも、引数にも置ける。

### 2. `return`、`val`、`initially`、`finally` の節

ハンドラーは、次の入れ子に下ろす。
外から順に並べる。

1. `initially(0)` の計算。ここで例外が起きれば、`finally` の節は走らない。
2. `finally` の節。[ADR 0065](0065-koka-int-finally-and-float-show-match-koka.md) の `finally` と同じ形で、内側の全てを囲む。
3. `final ctl` の節の本体と、再開しない節の値を受け取る所（3 節）。
4. `val` の節の右辺の計算。結果は変数に置き、その操作は変数を返す。
5. 操作の節と `return` の節を持つ `Handle`。

操作の節が一つも無いときは、5 を、本体の結果に `return` の節を当てる式にする。
`finally` か `initially` だけのハンドラーも受けいれ、本体の値を返す。
Koka 3.2.9 は誤りにするが、意味は一つに決まる。

`initially` の引数は、いつも `0` である。
Koka は二度目からの再開で `1` 以上を渡すが、mimoid は二度の再開を誤りにする（[ADR 0232](0232-run-nested-effect-handlers-correctly.md)）。

`finally` と `initially` は、一つのハンドラーに一つまでとし、二つ目は誤りにする。

### 3. 再開しないときの後始末

`ctl` と `final ctl` で宣言した操作は、値の代わりに次の結果を返す。
この型は下ろしの中だけにあり、利用者のプログラムからは見えない。

```text
Resumed v        操作の値は v である
Unwind m p       印 m のハンドラーまで、p を持って抜ける
```

操作を呼ぶ所は、`Resumed v` なら `v` を値とし、`Unwind m p` なら、それを例外として投げる。
途中の `finally` は、例外で抜けるときと同じ道で、後始末を走らせる。

節は、次のとおりに下ろす。

| 節 | 下ろし |
| --- | --- |
| `resume(v)` | `resume(Resumed v)` |
| `final ctl op(x) e` | `resume(Unwind m (Run (fn() e)))` |
| `ctl` の、再開しない枝の値 `r` | `resume(Unwind m (Done r))` |
| `ctl` の、再開する前の部分が投げた例外 `x` | `resume(Unwind m (Raise x))` |
| `raw ctl` の、再開しない枝 | 今と同じ。後始末を走らせない |

印 `m` は、ハンドラーを置くたびに新しく作る整数である。
同じ節を再帰で何重に置いても、自分の `Unwind` だけを受け取るためである。

`Unwind m p` を受け取る所は、`Handle` の外と、`ctl` の節の末尾でない `resume` の外の二つである。
受け取った所の値は、`p` が `Done r` なら `r`、`Run f` なら `f()` の値になり、`Raise x` なら `x` を投げる。
ほかの印の `Unwind` は、そのまま投げなおす。
節の末尾の `resume` は囲まない。
その `resume` の値はそのまま外へ返るので、外の所が受け取っても同じ値になるからである。

利用者の `try` など、`throw-exn` の節は、`Unwind` を捕まえずに投げなおす。

### 4. 再開する枝としない枝

`ctl` の節の本体の枝ごとに、`resume` があるかを調べる。
`resume` の無い枝だけを、3 節の表のとおりに終わらせる。
一つの枝で `resume` は多くても一度なので、残りの計算を二度使うことは無い。

`resume` を関数の値の中に置いた節は、再開するかが下ろすときに決まらない。
この形は、今と同じく誤りにする。
ただし、今の文面は中間表現のもので、場所を示さない。
次の文面にする。

```text
main.kk:7:12: `resume` inside a function value is not supported
```

### 5. 前の ADR との関係

| ADR | 部分 | 関係 |
| --- | --- | --- |
| [ADR 0065](0065-koka-int-finally-and-float-show-match-koka.md) | 再開せずに抜けるときの `fin` を扱わないこと | 置き換える。`I2` と `I3` は変えない |
| [ADR 0307](0307-reject-unsupported-expressions-and-patterns.md) | Koka の下ろせない形を誤りにすること | 補う。この ADR の形は下ろせるようになる |
| [ADR 0012](0012-general-handle-branches-and-dynamic-effects.md)、[ADR 0232](0232-run-nested-effect-handlers-correctly.md) | `Handle` の中間表現と下ろし | 変えない |

### 6. 文書

[仕様](../specifications.md)の Koka の節に、節の順序の表と、途中の後始末の表を書く。
「ハンドラーの操作が再開せずに抜けるときは、`fin` は走らない」の文を除く。

## 実装しないこと

- 名前つきのハンドラーと、`scoped` の効果。
- `raw ctl` の `resume` を、節の外へ持ち出すこと。`finalize` を利用者が呼ぶ形も含む。
- 二度以上の再開。
- 途中に `finally` が無いと分かるときの速い下ろし。正しい動きを先に入れ、遅くなった分は計って記録する。

## 型とデータ構造

```rust
/// ハンドラーの節。`with`、`handle`、`handler` が同じ形を使う。
struct HandlerClauses<'a> {
    ops: Vec<OpClause<'a>>,
    vals: Vec<(String, &'a CstNode)>,
    ret: Option<&'a CstNode>,
    initially: Option<&'a CstNode>,
    finally: Option<&'a CstNode>,
}

enum OpSort {
    Fun,
    Ctl,
    FinalCtl,
    RawCtl,
}
```

`Unwind` は、下ろしが作る構築子の値とし、`Throw` で投げる。
Koka の例外の値とは、構築子の違いで見分ける。

## 不変条件

- `I1`: `handle(action) { 節 }` と、`handler { 節 }` を `action` に当てた結果は、同じ節の `with handler` と同じである。
- `I2`: 節は、調査の「節の順序」の表の順に走る。
- `I3`: 始まった途中の後始末は、`raw ctl` を除き、普通に終わるとき、例外のとき、再開せずに抜けるときのどれでも、ちょうど一度走る。
- `I4`: 再開せずに抜けるとき、途中の後始末は内から外へ走り、`final ctl` の節の本体はその後に、`ctl` の節の本体はその前に走る。
- `I5`: 再開した先が抜けたときの節の値は、抜けた操作を扱うハンドラーの、最も内側の `resume` の値になる。
- `I6`: 利用者の `try` は、再開しない操作で抜けることを捕まえない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 最上位の `val` の `handler`、引数で渡した `handler`、`handle` の式 | `with handler` と同じ値 | `I1` |
| `return` の節だけの `handle` | 節を当てた値 | `I1`、`I2` |
| 全ての節を持つハンドラーが普通に終わる | `initially(0)`、`val`、本体、`return`、`finally` | `I2` |
| `initially`、`val` の右辺、`return` の節が、それぞれ例外を投げる | 後始末は、`initially` では走らず、ほかでは一度走る | `I2` |
| `val` の操作を 0 回、2 回読む | 右辺の計算はどちらも一度 | `I2` |
| 途中の `finally` が 0 個、1 個、2 個で、`final ctl` で抜ける | 内から外へ走り、その後に節 | `I3`、`I4` |
| 同じ形で、`ctl` が再開しない | 節の後に、内から外へ走る | `I3`、`I4` |
| `ctl` が、再開の前か後に例外を投げる | 後始末は一度。例外が外へ伝わる | `I3` |
| `if` の一方だけで再開する節 | どちらの枝でも後始末は一度 | `I3` |
| 途中の後始末が例外を投げる | 残りの後始末の後に、その例外 | `I3` |
| `raw ctl` が再開しない | 後始末は走らない | `I3` |
| 調査の `flip` と `stop` のプログラム | 調査の七行 | `I5` |
| 同じハンドラーを再帰で二重に置き、内側の操作で抜ける | 内側だけが受け取る | `I5` |
| 途中に `try` がある | `try` の節は走らない | `I6` |

## 受けいれ条件

- `A1`: 不変条件の表のプログラムが、ネイティブと wasm で、最適化の有無によらず、Koka 3.2.9 と同じ出力になる。
- `A2`: 今の Koka の試験が、全て通る。
- `A3`: 20 個のライブラリの 329 ファイルのうち、前に通ったものが全て通る。通る数を、前後で記録する。
- `A4`: 効果を使う Koka のプログラムの、命令数と実行ファイルの大きさを、変更の前後で一度計り、記録する。上限は決めない。

## テスト設計

試験は `languages/koka/tests/adr0328.rs` に置く。

| 名前 | 内容 |
| --- | --- |
| `adr0328_i1_handler_values_and_handle` | 表の `I1` の行 |
| `adr0328_i2_clauses_run_in_order` | 表の `I2` の行 |
| `adr0328_i3_i4_finalizers_run_once` | 表の `I3` と `I4` の行 |
| `adr0328_i5_an_exit_returns_to_the_innermost_resume` | 表の `I5` の行 |
| `adr0328_i6_try_does_not_catch_an_exit` | 表の `I6` の行 |

`A3` は、CI の一時の workflow で一度だけ計る。
`A4` は、段を入れる PR で一度だけ計り、`docs/benchmarks/` に記録する。

## トレードオフ

`ctl` の操作は、値を `Resumed` で包む分だけ遅くなる。
`final ctl` は、今は残りの計算を捨てるだけだが、例外で一段ずつ抜ける形になる。
`fun` と `val` の操作は、必ず再開するので、包まず、今のままにする。

中間表現に、後始末の節を足す案もある。
この案では、`Handle` の三つの下ろしかたの全てと、二つの後段で、後始末を扱う必要がある。
フロントエンドの中だけで済む方法があり、今の mimoid で動くことも確かめたので、中間表現は変えない。

再開しないときの後始末を、誤りにして止める案もある。
後始末を走らせずに進むよりはよいが、`final ctl` と `finally` をともに使うプログラムが、全て動かなくなる。

## 参考文献

- koka-lang/koka [`lib/std/core/hnd.kk`](https://github.com/koka-lang/koka/blob/a73c1c107e6371bcc7afa1167e0c50a75bc1df40/lib/std/core/hnd.kk) の `finally-prompt`、`initially-prompt`、`protect`、`finalize`
