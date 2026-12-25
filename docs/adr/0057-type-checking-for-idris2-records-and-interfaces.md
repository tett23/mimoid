# ADR 0057: 型の検査を言語のフロントエンドの共通の部品にし、Idris 2 の `record` と `interface` を型で下ろす

Status: superseded [{"part":"実装しないことの、`with` の型の精密化と `auto` の引数の探索のうち、`with` の内側の節で分かる等しさを型に当てはめることと、式の `_` と `%search` の値を決めること","by":["docs/adr/0323-lower-remaining-idris-forms.md"],"kind":"replace"}]

## 文脈

Scala 3、F#、OCaml、Idris 2、Koka のフロントエンドは、型を推論せずに下ろす。
型の宣言は、引数の数と浮動小数点数の位置を知るためだけに読む。
Haskell のフロントエンドは、[ADR 0049](0049-haskell-base-library-for-peg-runtime.md) で Haskell 98 の型の推論と型クラスの辞書渡しを足す途中である。

型の無い下ろしでは、値の型で意味が決まる構文を下ろせない。
Idris 2 の `interface` は、`pure` や `neutral` のように、結果の型にしか `interface` の型が現れないメソッドを持つ。
このメソッドは、実行時の値を見ても、どの実装かを選べない。
同じ名前のフィールドを持つ二つの `record` の射影も、型を見ずには選べない。
Scala 3 の `given` と `using`、F# の演算子の多重定義、OCaml と Koka の型による曖昧さの解消も、同じく型が要る。

この ADR は、型の項、単一化、`interface` の実装の解決を、`languages/common` の共通の部品として足し、最初に Idris 2 のフロントエンドで使う。
Idris 2 では、宣言の型から式の型を検査し、`record` のフィールドと `interface` のメソッドを型で選んで下ろす。
ほかの言語は、この部品を使う ADR を、言語ごとに後で書く。

## 調査した事項

`mimoid` の main（`3bd3627`）の Idris 2 のフロントエンドと、選んだ 10 個の Idris 2 のライブラリの 371 個の `.idr` ファイルを調べた。
宣言の数は、各ファイルを `mimoid-idris2 <ファイル> --dump-cst` で構文木にして数えた。
式の中の更新と射影は構文木の出力に出ないので、ソースを正規表現で数えた。

| 項目 | 数 | ファイル |
| --- | --- | --- |
| `record` の宣言（`RecordDecl`） | 183 | 89 |
| 型の引数を持つ `record` | 74 | 49 |
| `record` の更新 `{ f := v }` と `{ f $= g }` | 69 | 31 |
| 射影の節 `(.f)` | 113 | 21 |
| `interface` の宣言（`IfaceDecl`） | 79 | 49 |
| 既定の実装を持つ `interface` | 1 | 1 |
| `interface` の実装（`ImplDecl`） | 3,221 | 152 |
| 名前を付けた実装 `[name]` | 15 | 10 |
| 制約 `=>` を持つ実装 | 202 | 47 |

実装の多くは、`ToFFI` と `FromFFI`（各 629）、`JSType`（488）、`SafeCast`（383）で、DOM のバインディングの生成したソースに集まる。
[ADR 0056](0056-nested-modules-and-namespaces-in-language-frontends.md) を入れたコンパイラでライブラリの全体をコンパイルすると、10 個のうち 5 個は `RecordDecl` で、3 個は `ImplDecl` で、2 個は `ParamDecls` で最初に止まる。

Idris 2 のフロントエンドには、型の推論、単一化、辞書渡しの作りが無い（`lower.rs` を `dict`、`infer`、`unif` で検索して 0 件）。
Idris 2 は、最上位の定義に型の宣言を求め、無ければ `No type declaration for` のエラーにする（idris-lang/Idris2 の `src/Core/Core.idr` 343 行）。
したがって、最上位の関数の型は、推論せずに宣言から読める。

Haskell の [ADR 0049](0049-haskell-base-library-for-peg-runtime.md) の作業のブランチ（`feat/adr-0049-types`、`452ef1d`）は、`languages/haskell/src/types.rs` に、型の項（`Ty`）、述語（`Pred`）、型の図式（`Scheme`）、クラスとインスタンスの情報（`ClassInfo`、`InstInfo`）、辞書（`Dict`）を置いている。

## 実装すること

### 共通の部品

`languages/common/src/types.rs` に、言語に依らない次の部品を置く。

- 型の項。型の構築子（修飾した名前）、型の変数、メタ変数、適用、束縛の名前と暗黙か明示かと多重度を持つ関数の型（依存の関数の型を含む）、型の中に現れる値のリテラルからなる。
- メタ変数の置き換えを持つ単一化。出現の検査をする。
- `interface`（Haskell の型クラスに当たる）と実装の表、制約の解決。Idris 2 の `=>` の制約は `{auto _ : C}` の糖衣であり、この ADR が解決する `auto` の引数は、`interface` の制約だけである。制約は、`interface` の名前と型の項の並びである。解決は、実装の頭の型と制約の型を単一化して実装を選び、実装の制約を再帰的に解決して、辞書の項を返す。
- 辞書の下ろし。辞書は、メソッドの実装を順に並べた構築子の値にする。制約を持つ関数は、辞書を先頭の引数で受け取る。

型の項と辞書の形は、[ADR 0049](0049-haskell-base-library-for-peg-runtime.md) の `types.rs` を元にする。
Haskell のフロントエンドをこの部品に移すのは、[ADR 0049](0049-haskell-base-library-for-peg-runtime.md) の実装の後の ADR に回す。

### Idris 2 の型の検査

Idris 2 の下ろしの前に、型の検査を置く。
検査は双方向にする。
最上位の関数の型は宣言から読み、本体の式を、宣言の型に照らして検査する。
局所の束縛、ラムダ、`let` の型は、単一化で推論する。
暗黙の引数（`{a : Type}`、宣言に現れる自由な小文字の型の変数）は、メタ変数にして単一化で決める。

依存型は、次の範囲だけを扱う。

- 型の中の値の項は、構築子の適用と変数だけを、型の項として比べる。
- 型の中で関数を呼ぶ項（`Vect (n + m) a` の `n + m` など）は、評価せず、同じ形の項とだけ等しいとする。
- `Type` を返す最上位の定義の呼び出しは、定義の本体が一つの式で、引数を代入した結果が構築子の適用になるときだけ、その結果で置き換える（一段の展開）。これ以外の、型の中の関数の評価はしない。

これらで型を決められない式は、型の検査を諦めて、その式の型を「決まらない」とする（`Ty::Undetermined`）。
これは [ADR 0053](0053-uniform-representation-for-values-in-untyped-positions.md) の値の表現の `Unknown` とは別のものである。
型の決まらない式は、型の要らない下ろしなら今までどおり下ろす。
型が要る下ろし（`interface` のメソッドの選択、`record` のフィールドの選択）で型が決まらないなら、`` <行>:<列>: cannot determine the type for `<名前>` `` のエラーにする。
`<名前>` は、選べなかったメソッドかフィールドの名前である。
当てはまる実装が無い制約は、`` <行>:<列>: no implementation of `<interface>` for `<型>` `` のエラーにする。
型の宣言と食い違う型が分かった式は、`<行>:<列>: type mismatch` のエラーにする。
今まで下ろせたプログラムでも、型の宣言と食い違う式を持つものは、このエラーで止まるようになる。

下ろしが名前で照合する組み込みの関数（`show`、`pure`、`the` など、`lower.rs` 1597 行、1663 行、1666 行）と、宣言した `interface` のメソッドが同じ名前のときは、[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の解決の順で、`interface` のメソッドが先に見つかる。
プログラムが宣言していない `Show` などの Prelude の `interface` は、今までどおり組み込みの照合で下ろす。

型は実行時に消す。
型の引数と、`0` の多重度の引数は、下ろした関数の引数に含めない。

### `record`

`record` は、構築子が一つの `data` に、フィールドの射影の関数を足したものとして下ろす。
構築子の引数は、明示のフィールドを宣言の順に並べたものである。
`constructor` の節が無いときは、Idris 2 と同じく、ソースから名指せない構築子（idris-lang/Idris2 の `src/Idris/Desugar.idr` 1288-1289 行の `__mk<R>`）を作る。
`a, b : T` は二つのフィールドとして数える。

フィールドの射影は、`record` ごとに別の関数にし、`R.f` の名前で修飾する。
`f r`、`r.f`、`(.f)` は、`r` の型の `record` の射影を選ぶ。
更新 `{ f1 := v1, f2 $= g } r` は、`r` の型の `record` の構築子で値を組み直す。

### `interface` と実装

`interface` は、メソッドの型を並べた辞書の型として下ろす。
実装は、辞書の値を返す最上位の定義として下ろす。
制約付きの実装（`Show a => Show (List a)`）は、制約の辞書を受け取って辞書を返す関数にする。
名前を付けた実装（`[name]`）は、制約の解決の候補にせず、`@{name}` で明示したときだけ使う。
メソッドの呼び出しは、型の検査で決めた型から制約を解決し、選んだ辞書からメソッドを取り出す形に下ろす。
既定の実装は、実装がメソッドを定義しないときに、辞書に入れる。
`interface` の親の制約（`interface Eq a => Ord a`）は、辞書に親の辞書を含めて下ろす。

## 実装しないこと

- 依存型の型の検査の全体（型の中の関数の評価、全域性の検査、`with` の型の精密化、`interface` の制約のほかの `auto` の引数の探索）。
- ほかの言語のフロントエンドへの型の検査。言語ごとに後の ADR にする。
- Haskell のフロントエンドの共通の部品への移し替え。[ADR 0049](0049-haskell-base-library-for-peg-runtime.md) の実装の後の ADR にする。
- `%runElab`、`%transform`、`parameters`、`using`。[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) のエラーのまま残す。
- 入れ子の `record` の更新 `{ a.b := v }`。調べた範囲に使われていない。

## 型とデータ構造

```rust
/// languages/common/src/types.rs
pub enum Ty {
    Con(String),           // 修飾した型の構築子の名前
    Var(String),           // 宣言の型の変数
    Meta(u32),             // 単一化で決めるメタ変数
    App(Box<Ty>, Box<Ty>),
    Pi { name: Option<String>, implicit: bool, quantity: Quantity, dom: Box<Ty>, cod: Box<Ty> },
    Lit(Literal),          // 型の中の値のリテラル
    Undetermined,          // 型の検査を諦めた式の型
}

pub struct Constraint { pub iface: String, pub args: Vec<Ty> }

pub struct Instance {
    pub iface: String,
    pub head: Vec<Ty>,           // 型の変数を含む頭
    pub context: Vec<Constraint>,
    pub symbol: String,          // 辞書を返す関数の記号
    pub named: Option<String>,   // `[name]` の名前
}

pub enum Dict {
    Instance { symbol: String, args: Vec<Dict> },
    Param(usize),                // 関数が受け取った辞書の引数
}

pub struct Subst { /* メタ変数から型への写像 */ }

pub fn unify(s: &mut Subst, a: &Ty, b: &Ty) -> Result<(), String>;
pub fn resolve(instances: &[Instance], s: &Subst, c: &Constraint) -> Result<Dict, String>;
```

`interface` と実装の表は、[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の公開の名前の表に載せ、ほかのモジュールの実装も解決の候補にする。

## 不変条件

- `I1`: 最上位の関数の本体のうち、型が決まった式の型が宣言の型と食い違うと、`type mismatch` のエラーになる。
- `I2`: `record` の値は、構築子が一つの `data` の値として作られ、パターンで分解できる。
- `I3`: 同じ名前のフィールドを持つ二つの `record` の値に射影を当てると、それぞれの型の `record` のフィールドを返す。
- `I4`: `record` の更新は、指定したフィールドだけを差し替えた新しい値を返し、元の値を変えない。
- `I5`: `interface` のメソッドの呼び出しは、型の検査で決めた型の実装を使う。結果の型にしか `interface` の型が現れないメソッド（`neutral`、`pure`）も同じである。
- `I6`: 制約付きの実装は、制約の実装を再帰的に解決して使う。
- `I7`: 当てはまる実装が無い制約は `no implementation of` の、型が要るのに型が決まらない式は `cannot determine the type for` の、コンパイルのエラーになる。
- `I8`: 名前を付けた実装は、`@{name}` で明示したときだけ使われる。
- `I9`: 既存のテストのプログラムは、プログラムを変えずに同じ出力を出す。ただし、[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) のテストのうち `record` と実装を下ろせない宣言の例にしたものは、受けいれ条件 `A2` のとおり入力を替える。
- `I10`: ほかのモジュールの公開の実装も、制約の解決の候補になる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `f : Int -> Int` と `f x = "a"` | `type mismatch` | `I1` |
| `record P where constructor MkP; x, y : Int` と `(MkP 1 2).y` | `2` | `I2` |
| `record A` と `record B` がともに `name : String` を持ち、`name (MkA "x") ++ name (MkB "y")` | `"xy"` | `I3` |
| `{ x := 5 } p` の後の `p.x` と新しい値の `.x` | 元は変わらず、新しい値は `5` | `I4` |
| `interface Mon a where neutral : a` と、`neutral = 0` の `Mon Int` と `neutral = "e"` の `Mon String`、`the Int neutral` と `the String neutral` | `0` と `"e"` | `I5` |
| 宣言した `interface Sh a where sh : a -> String` と、`sh = show` の `Sh Int` と、`Sh a => Sh (List a)` の実装（要素の `sh` をつなぐ）、`sh [1, 2]` | `"12"` | `I6` |
| 実装の無い型への `sh` | `no implementation of` | `I7` |
| 型の決まらない式（型の中で再帰の関数を呼ぶ式）の射影 | `cannot determine the type for` | `I7` |
| `[rev] Sh Int`（`sh x = "r"`）と、`Sh a => a -> String` の関数 `g` に `g  1` と `g 1` | `"r"` と `"1"` | `I8` |
| ほかのモジュールで `public export` した `Sh Int` の実装と `sh 1` | `"1"` | `I10` |

## 受けいれ条件

- `A1`: 境界の表の各行のテストが通る。
- `A2`: 既存のテストが、テストのプログラムを変えずに全て通る。[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) のテストで `record` と `implementation` を下ろせない宣言の例にしたものは、下ろせない宣言のまま残る別の形に入力を替える。
- `A3`: 選んだライブラリの検査を回し直し、`RecordDecl` と `ImplDecl` が最初のエラーになるファイルが無くなったか、残ったものの理由を、`docs/research/` の新しい文書に記録する。

## テスト設計

`languages/common/tests/` に、単一化と制約の解決のテストを、`languages/idris2/tests/` に、境界の表の行ごとのテストを先に書き、失敗することを確かめてから実装する。
テストの名前は `adr0057_i5_result_only_method_uses_the_inferred_instance` のように、ADR の番号と不変条件の番号で始める。
出力を確かめる行は、ネイティブと Wasm の両方で動かす。
`A3` は手で動かして確かめる。

## トレードオフ

実行時の構築子のタグでフィールドや実装を選ぶ作りなら、型の検査は要らない。
しかし、結果の型にしか現れないメソッドを選べないので、`interface` を下ろせない。
タグで選ぶ作りを先に入れても、型の検査を入れたときに捨てることになる。

型の検査を Idris 2 だけに作らず共通の部品にするのは、Scala 3、F#、OCaml、Koka も、型で意味が決まる構文を持つからである。
単一化と制約の解決は言語に依らないので、言語ごとに作り直さずに済む。
代わりに、最初の部品の形が、後の言語に合わない場合がある。
後の言語で形を変えるときは、その言語の ADR で変える。

依存型を部分だけ扱う選択は、型を決められない式を残す。
型の要らない下ろしでは型を不明のまま進めるので、今通るプログラムは止めない。
型が要る箇所でだけエラーにするので、誤ったフィールドや実装を選ぶことはない。

## 参考文献

- [ADR 0049](0049-haskell-base-library-for-peg-runtime.md)
- [ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md)
- [ADR 0052](0052-module-qualified-symbols-and-import-resolution.md)
- [ADR 0056](0056-nested-modules-and-namespaces-in-language-frontends.md)
- Idris 2 documentation, "Records" と "Interfaces"。https://idris2.readthedocs.io/en/latest/tutorial/typesfuns.html 、https://idris2.readthedocs.io/en/latest/tutorial/interfaces.html
- idris-lang/Idris2 の `src/Core/Core.idr` 343 行（`NoDeclaration`）と `src/Idris/Desugar.idr` 1288-1289 行（`mkConName`）。手元の clone の版で読んだ
- 調べた版: tett23/mimoid `3bd3627` の `languages/idris2/grammar/Idris2.hpeg` と `languages/idris2/src/lower.rs`、ブランチ `feat/adr-0049-types`（`452ef1d`）の `languages/haskell/src/types.rs`
