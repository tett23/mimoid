# ADR 0066: Koka の大きな整数のパターン、添字、型の決まらない演算子の下ろしの不具合を直す

Status: accepted

## 文脈

[ADR 0065](0065-koka-int-finally-and-float-show-match-koka.md) の実装の後に、Koka のフロントエンドで、誤った値を出すか、実行時に落ちる下ろしが三つ見つかった。
[ADR 0063](0063-fix-silently-wrong-lowering-of-lambdas-arguments-and-active-patterns.md) は、誤った値を黙って出す下ろしを直し、直せない形をエラーにすると決めた。
この ADR は、見つかった三つを同じ方針で直す。

## 調査した事項

`mimoid` の main（`f852b9f`）と同じ内容のコンパイラ（ブランチ `impl/adr-0065` のリリースのビルド）で、次のプログラムを `mimoid-koka <ファイル> -o x && ./x` で動かした。

大きな整数のリテラルのパターンは、何にでも当たる。

```koka
fun f(x : int) : string
  match x
    18446744073709551616 -> "big"
    _ -> "other"
fun main()
  println(f(1))
  println(f(18446744073709551616))
```

期待する出力は `other` と `big` だが、`big` と `big` を出した。
`languages/koka/src/lower.rs` 2509 行の `lower_pat_atom` は、2549-2556 行で、64 ビットに収まる整数のリテラルだけを整数のパターンにし、`BigIntLit` は既定の分岐で何にでも当たるパターン（`Pat::Wild`）にする。

リストの添字 `xs[i]` は、文字列のバイトの読み出しとして下ろされる。
`val xs = [10,20,30]` の後の `println(xs[1].default(0))` は、期待の `20` を出さずに、セグメンテーション違反（終了コード 139）で落ちた。
`println(xs[1])` は、期待の `Just(20)` を出さずに、空の行を出した。
Koka の定義は、koka-lang/koka（`6ae3355`）の `lib/std/core/list.kk` 538 行の `pub fun @index( xs : list<a>, n : int ) : maybe<a>` である。
`lower.rs` 2046-2068 行の `Indexer` の分岐は、配列と分かる値なら `ArrayGet` に、そうでなければ `StrByteAt` に下ろし、リストと `maybe` を返す `@index` を区別しない。
添字への代入（1953-1964 行）も、`ArraySet` に決め打ちである。
Koka のベクタの添字への代入は、`lib/std/core/vector.kk` 53 行の `pub inline fun assign/@index( ^self : local-var<s,vector<a>>, ^index : int, assigned : a )` であり、`var` で束ねたベクタにだけ使える（`test/jsgen/vector-assign.kk`）。

型の決まらない演算子は、整数の演算子として下ろされる。
`fun g(a, b) a == b` の後の `println(g('a', 'b'))` は、期待の `False` を出さずに、セグメンテーション違反で落ちた。
`languages/koka/src/typeck.rs` 1838-1841 行は、演算の片方の型が `float64`、`bool`、`char`、`string` と決まったときだけ、組み込みの演算（`Plan::RawOp`）を選ぶ。
型の変数のままのときは、`lower.rs` 1904-1917 行が、正確な整数の比較に下ろす。
文字の値は正確な整数の印を持たないので、比較の途中で値をポインタとして読み、落ちる。

## 実装すること

### 大きな整数のリテラルのパターン

`BigIntLit` のパターンは、照合する値と、そのリテラルの正確な整数の等しさの比較に下ろす。
[ADR 0065](0065-koka-int-finally-and-float-show-match-koka.md) の正確な整数の比較を使う。

### 添字

`e[i]` は、Koka と同じく `@index(e, i)` の呼び出しとして下ろす。
`@index` の多重定義（Koka の `std/core` では `list`、`vector`、`bytes`、`bslice`）は、[ADR 0061](0061-koka-type-directed-overloads-and-implicit-parameters.md) の型の検査で、`e` の型から選ぶ。
添字への代入 `e[i] := v` も、`assign/@index` の定義を同じく型で選ぶ。
型で一つに選べないときは、[ADR 0061](0061-koka-type-directed-overloads-and-implicit-parameters.md) の `ambiguous name` か `no overload of` のエラーにする。

### 型の決まらない演算子

`==`、`<`、`+` などの演算子は、Koka と同じく多重定義された名前として、[ADR 0061](0061-koka-type-directed-overloads-and-implicit-parameters.md) の型の検査で選ぶ。
演算の両方の型が型の変数のままで、型を決められないときは、整数に決め打ちせず、[ADR 0061](0061-koka-type-directed-overloads-and-implicit-parameters.md) の `ambiguous name` のエラーにする。
整数のリテラルだけからなる演算など、型が `int` と決まるときは、[ADR 0065](0065-koka-int-finally-and-float-show-match-koka.md) の正確な整数の演算に下ろす。

## 実装しないこと

- 型の注釈の無い多相の関数に、演算子を渡す暗黙の引数を自動で足す仕組み（Koka も足さない）。多相の関数の中の演算子は、呼ぶ側の型で選ばず、定義の中で型が決まらなければエラーにする。
- `@index` 以外の糖衣の総点検。見つけたものは、この ADR と同じく ADR にして直す。

## 不変条件

- `I1`: 大きな整数のリテラルのパターンは、等しい値にだけ当たる。
- `I2`: `xs[i]` は、`xs` の型の `@index` を呼び、リストでは `maybe` を返す。
- `I3`: 添字への代入は、型で選んだ `assign/@index` の定義を呼ぶ。
- `I4`: 型の決まらない演算子は、整数に決め打ちせず、`ambiguous name` のエラーになる。
- `I5`: 型が決まる演算子の結果は、今と同じである。
- `I6`: 既存のテストのプログラムは、プログラムを変えずに同じ出力を出す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 調査した事項の大きな整数のパターンのプログラム | `other`、`big` | `I1` |
| `val xs = [10,20,30]` と `println(xs[1].default(0))`、`println(xs[5].default(-1))` | `20`、`-1` | `I2` |
| `println(xs[1])` | `Just(20)` | `I2` |
| `var v := vector(3, 0)`、`v[1] := 5` の後の `println(v[1])` | `5` | `I3` |
| `fun g(a, b) a == b` と `g('a', 'b')` | `ambiguous name` | `I4` |
| `fun g(a : char, b : char) a == b` と `g('a', 'b')` | `False` | `I5` |
| `println(1 + 2)` | `3` | `I5` |

## 受けいれ条件

- `A1`: 境界の表の各行のテストが通る。
- `A2`: 既存のテストが、テストのプログラムを変えずに全て通る。

## テスト設計

`languages/koka/tests/` に、境界の表の行ごとに一つのテストを先に書き、失敗することを確かめてから実装する。
テストの名前は `adr0066_i2_list_index_returns_maybe` のように、ADR の番号と不変条件の番号で始める。
出力を確かめる行は、ネイティブと Wasm の両方で動かす。

## トレードオフ

型の決まらない演算子をエラーにする選択は、Koka でも型の検査で止まるプログラムを止め、エラーの文言だけが違う。
Koka の型の検査（`src/Type/InferMonad.hs` 718 行の `resolveNameEx`）は、名前に合う定義が二つ以上残ると、793 行で `identifier ... cannot be resolved` のエラーを出す。
Koka のテスト `test/overload/wrong/overload1.kk` の `fun wrong(x) show(x)` は、このエラーになる（`overload1.kk.out`）。
`(==)` も、`std/core` の `int.kk` 44 行、`char.kk` 24 行、`bool.kk` 20 行などに多重定義があるので、`fun g(a, b) a == b` は同じ形で止まると読める（Koka では動かしていない）。
誤った値や実行時の落ちよりは、コンパイルのエラーのほうが [ADR 0063](0063-fix-silently-wrong-lowering-of-lambdas-arguments-and-active-patterns.md) の方針に合う。

添字を `@index` の呼び出しにする選択は、Koka の定義をそのまま使うので、リストの添字が線形の時間になる。
これは Koka と同じである。

## 参考文献

- [ADR 0061](0061-koka-type-directed-overloads-and-implicit-parameters.md)
- [ADR 0063](0063-fix-silently-wrong-lowering-of-lambdas-arguments-and-active-patterns.md)
- [ADR 0065](0065-koka-int-finally-and-float-show-match-koka.md)
- koka-lang/koka `6ae3355` の `lib/std/core/list.kk` 538 行、`lib/std/core/vector.kk` 53 行、`src/Type/InferMonad.hs` 718-797 行、`test/overload/wrong/overload1.kk`
- 調べた版: tett23/mimoid `f852b9f` の `languages/koka/src/lower.rs`、`languages/koka/src/typeck.rs`
