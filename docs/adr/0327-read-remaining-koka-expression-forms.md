# ADR 0327: Koka の `with e`、`ctx`、リストのパターンなど、残った形を下ろす

Status: accepted-pending {"depends":["docs/adr/0307-reject-unsupported-expressions-and-patterns.md"]}

## 文脈

`mimoid-koka` は、下ろしかたの無い式とパターンを、コンパイルの誤りにする（[ADR 0307](0307-reject-unsupported-expressions-and-patterns.md)）。
この誤りになる形の多くは、今ある下ろしに書き換えるだけで動く。
関数の最後の引数を渡す `with e` や、リストのパターン `[a, b]` がそうである。

この ADR は、そのような六つの形の下ろしを足す。
ハンドラーの形（式の `handle` と `handler`、`finally` の節など）は、後始末の順序を決める必要があるので、[ADR 0328](0328-run-koka-finalizers-when-an-operation-does-not-resume.md) で扱う。

## 調査した事項

調査は 2026-12-25 に行った。
正しい結果は、Koka 3.2.9 で `koka -e` により実行した出力である。
今の結果は、`a7af6eda` の `mimoid-koka` を aarch64 の macOS で動かしたものである。

### 今の動き

| プログラム | Koka 3.2.9 | mimoid |
| --- | --- | --- |
| `with f` | 動く | `` unsupported expression `WithStat` `` |
| `match xs { [a] -> a; _ -> 0 }` | 動く | `` unsupported pattern `PatAtom` `` |
| `(val q = 3 in q + 1)` | `4` | `` unsupported expression `ValExpr` `` |
| `val f = ({ 3 })` | 引数の無い関数になる | `` unsupported expression `Block` `` |
| `match p { Pt(y = b) -> b }` | 動く | `` unsupported pattern `NamedPattern` `` |
| `ctx Cons(1, hole)` | 動く | `` unsupported expression `Atom` `` |

koka-lang/koka の `test` と `samples` にある 784 ファイルで、これらの形を数えた。
ハンドラーでない `with` は約 86 か所、`val … in` は 17 か所、`ctx` は 5 か所である。
この数は、文字列の検索による大まかなものである。

埋め込んだ標準のライブラリにも、同じ形がある。
`std/core/exn.kk:67` の `with try fn(exn)`、`std/core/list.kk:184` の `ctx`、`std/os/flags.kk:174` の `Req( help=h )`、`std/os/path.kk:132` の `({ … })` である。
これらを使うプログラムは、実行した所で止まる。

### `with`

`with e` は、同じ塊の残りを関数にし、`e` の最後の引数として渡す。
Koka の構文解析器（`src/Syntax/Parse.hs` の `applyToContinuation`）は、次の決まりで書き換える。

- `e` が呼び出し `f(a)` なら、引数を足して `f(a, fn() { 残り })` にする。`e` を囲む括弧は外して見る。
- ほかの式なら、`e(fn() { 残り })` にする。
- `with x <- e` と `with x = e` なら、関数の引数を `x` にする。

次の表は、動かして確かめた結果である。

| プログラム | 結果 |
| --- | --- |
| `with f(1, b = 2)`。`f` は `(a, b, k)` を受ける | 残りが `k` に渡る |
| `with f`。`f` は `(k, n = 3)` を受ける | 残りが `k` に渡り、`n` は `3` になる |
| `with x <- [1,2].foreach` と、`foreach()` | どちらも `1`、`2` を順に書く |
| `with x = [1,2].foreach` | 同じ |
| `with x : int <- …`、`with _ <- …` | 動く |
| `with (a, b) <- …` | Koka 3.2.9 の内部の誤りで、コンパイルできない |

### `ctx`

`ctx e` は、`e` の中の `hole` を穴として残した値を作る。
`c ++. x` は穴に `x` を入れ、`c ++ d` は穴に別の `ctx` を入れる。

```koka
val c = ctx Cons(nz(1), Cons(nz(2), hole))
println((c ++. [3]).show)
println((c ++. [4]).show)
```

`nz` が引数を書いてから返すとき、出力は `e1`、`e2`、`[1,2,3]`、`[1,2,4]` である。
穴のほかの部分は、`ctx` を作るときに一度だけ計算する。
同じ `ctx` は、何度使っても、前の結果を変えない。

穴を置けるのは、構築子の引数の中だけである。
リストの式 `ctx [nz(1), hole]` と、穴だけの `ctx hole` も動く。
次の形は、Koka 3.2.9 の型の誤りになる。

- 穴が無い `ctx Cons(1, _)`、穴が二つある `ctx (hole, hole)`
- `ctx Cons(1, g(hole))` のように、関数の引数にある穴
- `ctx Cons(1, if b then hole else Nil)` のように、分岐の中にある穴
- `ctx` の外の `hole`
- `ctx (1, hole)` のように、値型（ヒープに置かない型）の構築子を通る穴

mimoid は、`ctx` の値を、穴に入れる値を受けるクロージャとして持つ（`languages/koka/src/externs.rs` の `std/core/types/cctx`）。
`++` と `++.` は、もう下ろせる。

### パターン

構築子のパターンの引数は、順に書いた後に、欄の名前で書ける。
書かなかった欄は、どの値にも合う。
`Pt` が `x`、`y`、`z` を持つときの結果は、次のとおりである。

| パターン | 結果 |
| --- | --- |
| `Pt(z = c, x = a)`、`Pt(a, z = c)` | 名前の欄に合わせる |
| `Pt(a)`、`Pt` | 残りの欄を見ない |
| `Pt(b, x = a)`、`Pt(x = a, b)` | 誤り。順に書いた引数が `x` を取るので、`x` が残らない |
| `Pt(x = a, x = b)`、無い欄の `Pt(q = b)`、多すぎる `Pt(a, b, c, d)` | 誤り |

`[a, b]` は `Cons(a, Cons(b, Nil))` と、`[]` は `Nil` と同じである。
入れ子の `[[a],[b,_]]` も動く。

## 実装すること

### 1. `with e`

`with` の後がハンドラーでなければ、Koka と同じ書き換えをする。
塊の残りを関数の値にし、`e` の最後の引数にする。

型検査は、書き換えた後の呼び出しを、ふつうの呼び出しと同じに検査する。
このために、型検査と下ろしは、呼び出しを表す同じ中間の形を使う。
構文木に節を足して作り直すことはしない。

残りの部分は、一つの関数である。
その中の `return` は、その関数から抜ける（[ADR 0310](0310-lower-early-returns-as-exits.md)）。

`with (a, b) <- e` は、誤りにする。
Koka 3.2.9 でも動かないからである。

```text
main.kk:2:8: unsupported pattern in `with`
```

### 2. `ctx` と `hole`

`ctx e` は、`e` を次の二つに分けて下ろす。

1. 穴を通らない引数を、書いた順に計算し、変数に置く。
2. 穴の値を受けて、穴までの構築子を作るクロージャを作る。

`ctx hole` は、受けた値をそのまま返すクロージャになる。

型は `ctx<a>` か `cctx<a, b>` で、`a` は `e` の型、`b` は穴の型である。
穴の無い `ctx`、二つ以上の穴、構築子の引数でない所の穴、`ctx` の外の `hole` は、誤りにする。

```text
main.kk:2:11: `ctx` needs exactly one `hole`, under constructors only
main.kk:2:11: `hole` outside `ctx`
```

値型の構築子を通る穴は、受けいれる。
mimoid のクロージャでは、値型かどうかで結果が変わらない。

### 3. リストのパターン

`[p1, …, pn]` を、`Cons` と `Nil` のパターンに書き換える。

### 4. 欄の名前のパターン

構築子のパターンは、初めに順に書いた引数を前の欄から当て、次に名前の欄を当てる。
残った欄は `_` にする。
調査の表で誤りになる形は、次の文面の誤りにする。

```text
main.kk:6:32: `Pt` has no field `q` left to match
main.kk:6:39: field `x` is matched more than once
main.kk:6:27: `Pt` has 3 fields, but 4 patterns are written
```

### 5. `val p = e in e` と `({ … })`

`val p = e1 in e2` は、塊 `{ val p = e1; e2 }` と同じに下ろす。
式の位置にある塊は、引数の無い関数の値 `fn() { … }` に下ろす。

### 6. 標準のライブラリ

調査で挙げた四つの所が、止まらずに動くようになる。
標準のライブラリのソースは変えない。

### 7. 前の ADR との関係

| ADR | 部分 | 関係 |
| --- | --- | --- |
| [ADR 0307](0307-reject-unsupported-expressions-and-patterns.md) | Koka の下ろせない式とパターンを誤りにすること | 補う。この ADR の形は下ろせるようになる。ほかの形は誤りのままにする |
| [ADR 0090](0090-koka-user-extern-and-fixed-int-interop-boundary.md) | `cctx` をクロージャで持つこと | 変えない。`ctx` の式も同じ形にする |

### 8. 文書

[仕様](../specifications.md)の Koka の節に、六つの形の意味を書き、下ろせない形の一覧から除く。

## 実装しないこと

- 式の `handle` と `handler`、`finally`、`initially`、`val` の節。[ADR 0328](0328-run-koka-finalizers-when-an-operation-does-not-resume.md) で扱う。
- 名前つきのハンドラー（`with x <- named handler`）。
- `ctx` の穴へその場で書き込む最適化。Koka は、参照が一つなら構築子を写さずに書くが、mimoid は穴までの構築子を毎回作る。
- `_` の式。

## 型とデータ構造

```rust
/// 型検査と下ろしが同じに読む呼び出し。
struct CallForm<'a> {
    /// 計画を引く節。`with` では `WithStat` である。
    node: &'a CstNode,
    callee: &'a CstNode,
    args: Vec<ArgForm<'a>>,
}

enum ArgForm<'a> {
    Expr { name: Option<String>, node: &'a CstNode },
    /// `with` の後の部分。`param` は `x <- e` の `x` である。
    Rest { param: Option<&'a CstNode>, body: &'a CstNode },
}
```

## 不変条件

- `I1`: `with e` の塊の結果は、残りを関数にして `e` の最後の引数に渡した呼び出しの結果と同じである。
- `I2`: `ctx` の穴のほかの部分は、`ctx` の式を計算するときに、書いた順に一度だけ計算する。
- `I3`: `ctx` の値に何を入れても、同じ `ctx` を使う別の結果は変わらない。
- `I4`: リストのパターンは、長さと要素が全て合うリストにだけ合う。
- `I5`: 欄の名前のパターンは、書いた順によらず、名前の欄に合わせる。
- `I6`: Koka 3.2.9 がコンパイルの誤りにする形のうち、2 節で受けいれると決めたものを除く全てが、コンパイルの誤りになる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `with f`、`with f(1)`、`with f(1, b = 2)`、省ける引数が後にある `f` | 残りが最後の引数になる | `I1` |
| `with x <- [].map`、要素が一つのリスト | `[]`、一つの結果 | `I1` |
| `with` の後の `return` | 残りの関数だけから抜ける | `I1` |
| `ctx hole`、`ctx Cons(nz(1), Cons(nz(2), hole))` | 入れた値、`e1` と `e2` の後に結果 | `I2` |
| 同じ `ctx` に `[3]` と `[4]` を入れる | `[1,2,3]`、`[1,2,4]` | `I3` |
| `[]`、`[a]`、`[a, b]` に、長さ 0 から 3 のリスト | 同じ長さだけに合う | `I4` |
| `[[a],[b,_]]` | 入れ子に合う | `I4` |
| `Pt(z = c, x = a)`、`Pt(a, z = c)`、`Pt(a)`、`Pt` | 名前の欄。残りは見ない | `I5` |
| `val x = 2 in x`、外にも `x` がある | 内の `x` は外に影響しない | `I1` |
| 穴が無い、二つある、関数の引数にある、`ctx` の外にある | 2 節の誤り | `I6` |
| `Pt(q = b)`、`Pt(x = a, x = b)`、`Pt(b, x = a)`、引数が多い | 4 節の誤り | `I6` |
| `with (a, b) <- e` | 1 節の誤り | `I6` |

## 受けいれ条件

- `A1`: 不変条件の表のプログラムが、ネイティブと wasm で、Koka 3.2.9 と同じ出力になる。誤りの行は、表の誤りになる。
- `A2`: 今の Koka の試験が、全て通る。
- `A3`: 20 個のライブラリの 329 ファイルのうち、前に通ったものが全て通る。通る数を、前後で記録する。
- `A4`: 調査で挙げた標準のライブラリの四つの所を使うプログラムが、止まらずに動く。

## テスト設計

試験は `languages/koka/tests/adr0327.rs` に置く。

| 名前 | 内容 |
| --- | --- |
| `adr0327_i1_with_passes_the_rest_of_the_block` | 表の `I1` の行 |
| `adr0327_i2_i3_constructor_contexts` | 表の `I2` と `I3` の行 |
| `adr0327_i4_list_patterns` | 表の `I4` の行 |
| `adr0327_i5_field_patterns` | 表の `I5` の行 |
| `adr0327_i6_errors` | 表の `I6` の行 |
| `adr0327_a4_library_functions` | `try` の `error` を返す形、`std/os/path` の `path`、`std/os/flags` の使いかたの表示、`ctx` を使うリストの関数 |

`A3` は、CI の一時の workflow で一度だけ計る。

## トレードオフ

`ctx` をクロージャで持つので、末尾再帰で長いリストを作ると、要素の数だけクロージャがつながる。
Koka は、穴の場所を覚えて一定の時間で書き込む。
mimoid で同じことをするには、中間表現に、穴の場所を持つ値が要る。
今は正しい結果を先にし、速さは、使うプログラムを計ってから決める。
つながったクロージャを使うときの深さは、`A1` の試験で、長さ 100,000 のリストを作って確かめる。

`with e` を、構文木の書き換えで済ませる案もある。
書き換えると、型検査が節を引く鍵と、誤りの位置を作り直す必要がある。
そのため、型検査と下ろしが同じ `CallForm` を読む形にする。

## 参考文献

- koka-lang/koka [`src/Syntax/Parse.hs`](https://github.com/koka-lang/koka/blob/a73c1c107e6371bcc7afa1167e0c50a75bc1df40/src/Syntax/Parse.hs) の `withstat` と `applyToContinuation`
- koka-lang/koka [`lib/std/core/types.kk`](https://github.com/koka-lang/koka/blob/a73c1c107e6371bcc7afa1167e0c50a75bc1df40/lib/std/core/types.kk) の `cctx`
