# ADR 0061: Koka のフロントエンドで、型の検査により多重定義と暗黙の引数を選ぶ

Status: accepted-pending

## 文脈

[ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md) は、Koka の標準のライブラリを koka-lang/koka の `lib/std` のソースから下ろすと決め、型の推論を「実装しないこと」に入れた。
しかし、[ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md) の実装に入る前に調べると、`lib/std` の多くの名前は型で選ぶ多重定義であり、型の推論なしには下ろせないことが分かった。

Koka は、同じ名前の関数を、引数の型で選び分ける。
`std/core.kk` は `std/core/*` を `pub import` する（18-42 行）ので、同じ名前が複数のモジュールに並ぶ。
たとえば `show` は 12 個のモジュールに、`map` は 8 個のモジュールに、`take` は `list.kk` 205 行、`sslice.kk` 207 行、`bslice.kk` 102 行にある。
[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の解決の決まりで引くと、どれも `ambiguous name` になる。

Koka は、同じモジュールの中でも、修飾子を付けた名前で同じ名前を定義できる（locally qualified names）。
たとえば `console.kk` は、78 行に `string/println` を、82 行に `default/show/println` を定義し、修飾しない `println` はこの二つから型で選ばれる。
今の下ろしは、`fun int/foo` の定義を `int/foo` という名前で記録するので、修飾しない `foo` からは引けない（`languages/koka/src/lower.rs` の `declared_names`）。

さらに Koka は、暗黙の引数を型で埋める。
`list.kk` 139 行の `show( xs : list<a>, ?show : a -> e string )` は、要素の `show` を、要素の型から選んで受け取る。
`console.kk` 82 行の `default/show/println( x : a, ?show : a -> <console|e> string )` も同じである。
Koka のサンプル（`samples/learn/implicits.kk`）は、暗黙の引数を、呼び出しの位置で見える同じ名前の関数（局所の束縛を含む）から型で選ぶと説明する。

この ADR は、[ADR 0057](0057-type-checking-for-idris2-records-and-interfaces.md) の共通の型の部品を使い、Koka の式の型を検査して、多重定義と暗黙の引数を型で選ぶ。
[ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md) が「実装しないこと」で後の ADR に回した型による曖昧さの解消を、この ADR で決める。
[ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md) の実装は、この ADR の実装の後に行う。

## 調査した事項

koka-lang/koka（`6ae3355`）の `lib/std/core/*.kk` の公開の名前を、`pub` で始まる `fun`、`extern`、`val` の宣言の grep で数えると、45 個の名前が二つ以上のモジュールにある（推定であり、複数行の宣言は数えていない）。

`mimoid` の Koka の下ろしは、`println`、`show`、`sqrt`、`abs` などの 15 個の名前を、引数の形に依らず組み込みの演算に照合する（`languages/koka/src/lower.rs` 44-60 行）。
既存の E2E のテストは、`println(1)`（`languages/koka/tests/e2e.rs` 399 行）、`x.show`（116 行、281 行、369 行）、`sqrt(4.0)`（332 行）を使う。
`sqrt` と浮動小数点数の `abs` は、`std/core` ではなく `std/num/float64` にある。
したがって、[ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md) のとおり照合をやめて `std/core` の定義に切り替えると、既存のテストは型で選ばない限り下ろせない。

Koka の型は、Hindley-Milner の型に、効果の行（effect row）と、暗黙の引数を足したものである。
mimoid は効果を実行時のハンドラーで下ろすので（[ADR 0012](0012-general-handle-branches-and-dynamic-effects.md)）、下ろしは効果の型を使わない。

## 実装すること

### 型の検査

Koka の下ろしの前に、[ADR 0057](0057-type-checking-for-idris2-records-and-interfaces.md) の共通の部品（型の項、単一化、制約の解決）を使う型の検査を置く。
検査は、最上位の関数の型の宣言があればそれを使い、無ければ本体から推論する（Hindley-Milner と、最上位の関数の一般化）。
効果の行は、単一化の対象にせず読み飛ばす。

### 多重定義

修飾子を付けて定義した名前（`fun int/show`）は、修飾した名前（`int/show`）のほかに、修飾しない名前（`show`）の候補にもなる。
修飾しない名前が、[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の解決の順の同じ段で複数の定義に見つかったときは（複数のモジュールにある場合と、同じモジュールに修飾子の違う定義がある場合）、すぐには `ambiguous name` にせず、候補の全てを持つ。
呼び出しの引数の型と、期待する結果の型を、候補の型と単一化し、ちょうど一つが合えばそれを選ぶ。
二つ以上が合えば、[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) と同じ `` <行>:<列>: ambiguous name `<名前>` `` のエラーにする。
一つも合わなければ、`` <行>:<列>: no overload of `<名前>` for `<型>` `` のエラーにする。
`x.f(...)` と `x.f` の形は、それぞれ `f(x, ...)` と `f(x)` と同じに選ぶ。
修飾した名前（`list/take`、`int/show`）は、その修飾子に合うモジュールか修飾子の定義だけを候補にする。

### 暗黙の引数

`?name : T` の形の引数は、呼び出しが明示しなければ、呼び出しの位置で見える `name` の多重定義のうち、`T` を具体化した型に合うものを、同じ選び方で選んで渡す。
選んだ関数がさらに暗黙の引数を持てば、再帰的に選ぶ。

### 組み込みの照合と [ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md)

[ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md) の実装は、この ADR の実装の後に行う。
[ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md) の「今の下ろしが名前で照合する組み込みの関数のうち、`std/core` に定義があるものは照合をやめる」は、この ADR の型の検査が入ってから行う。
`std/core` に無い名前（`sqrt`、浮動小数点数の `abs`）は、[ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md) が埋め込む `std/num/float64` の定義を、同じく型で選ぶ。
`abs` は `std/core/int` と `std/num/float64` の両方にあるので、引数の型で選ぶ。

## 実装しないこと

- 効果の型の検査と、効果の多相の一般化。
- Koka の型クラスに当たる仕組み（Koka は持たない）。
- ほかの言語の多重定義（F# の演算子など）。言語ごとの後の ADR にする。

## 不変条件

- `I1`: 引数の型で一つに決まる多重定義の呼び出しは、その定義を呼ぶ。
- `I2`: 合う候補が二つ以上か、一つも無い呼び出しは、それぞれ `ambiguous name` と `no overload of` のエラーになる。
- `I3`: 明示しない暗黙の引数は、型に合う定義が渡される。
- `I4`: `x.f(...)` と `f(x, ...)`、`x.f` と `f(x)` は、同じ定義を選ぶ。
- `I5`: 修飾した名前は、その修飾子に合う定義だけから選ぶ。
- `I6`: 既存のテストのプログラムは、プログラムを変えずに同じ出力を出す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 同じモジュールに `fun int/tag(x : int) : string { "i" }` と `fun bool/tag(b : bool) : string { "b" }` を定義し、`tag(1) ++ tag(True)` | `"ib"` | `I1` |
| 同じ型の二つの `f` を別のモジュールで定義し、両方を `import` して `f(1)` | `ambiguous name` | `I2` |
| `int` を取る `f` だけがあり、`f("a")` | `no overload of` | `I2` |
| 1 行目の二つの `tag` と、`fun first-tag(xs : list<a>, ?tag : a -> string) : string { match xs { Cons(x, _) -> tag(x); Nil -> "" } }` を定義し、`[1,2].first-tag ++ [True].first-tag` | `"ib"`（暗黙の `?tag` は、要素の型の `tag`） | `I3` |
| 1 行目の二つの `tag` を定義し、`1.tag ++ tag(1) ++ True.tag ++ tag(True)` | `"iibb"` | `I4` |
| モジュール `a` に `pub fun f(x : int) : int { x + 1 }`、モジュール `b` に `pub fun f(x : string) : int { 0 }` があり、両方を `import` して `b/f(1)` | `no overload of`（`a` の `f` を選ばない） | `I5` |

## 受けいれ条件

- `A1`: 境界の表の各行のテストが通る。
- `A2`: 既存のテストが、テストのプログラムを変えずに全て通る。
- `A3`: この ADR と [ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md) の実装の後に、選んだライブラリの検査を回し直し、結果を `docs/research/` の新しい文書に記録する。

## テスト設計

`languages/koka/tests/` に、境界の表の行ごとに一つのテストを先に書き、失敗することを確かめてから実装する。
テストの名前は `adr0061_i3_implicit_show_is_selected_by_element_type` のように、ADR の番号と不変条件の番号で始める。
出力を確かめる行は、ネイティブと Wasm の両方で動かす。
`A3` は手で動かして確かめる。

## トレードオフ

多重定義を型で選ぶには、型の推論が要る。
代わりに、組み込みの照合を、名前で一つに決まるものにだけ減らす案なら、型の推論なしに進められる。
しかし、`show`、`map`、`take` のような最も多く使われる名前が照合のまま残り、Koka の意味と食い違う危険が続く。
[ADR 0057](0057-type-checking-for-idris2-records-and-interfaces.md) の共通の部品があるので、Koka の型の検査の追加は、部品の使い方の範囲で収まる。

効果の行を読み飛ばす選択は、効果で選び分ける多重定義を区別できない。
調べた範囲の多重定義は、値の引数の型で選べるものだったので、効果の型は要らない（推測）。

## 参考文献

- [ADR 0052](0052-module-qualified-symbols-and-import-resolution.md)
- [ADR 0057](0057-type-checking-for-idris2-records-and-interfaces.md)
- [ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md)
- koka-lang/koka `6ae3355` の `lib/std/core.kk` 18-42 行、`lib/std/core/list.kk` 139 行と 205 行、`lib/std/core/console.kk` 78 行と 82 行
- koka-lang/koka `6ae3355` の `doc/spec/news.mdk` 54 行（v3.0.1 で locally qualified names と implicit parameters を入れた記録）、`doc/spec/tour.kk.md` 66-87 行（dot selection）、`samples/learn/qualifiers.kk`（型による名前の選び分け）、`samples/learn/implicits.kk`（暗黙の引数）
- [ADR 0012](0012-general-handle-branches-and-dynamic-effects.md)
- 調べた版: tett23/mimoid `59471dd` の `languages/koka/src/lower.rs`、`languages/koka/tests/e2e.rs`
