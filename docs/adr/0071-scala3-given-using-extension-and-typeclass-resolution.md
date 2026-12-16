# ADR 0071: Scala 3 のフロントエンドで、型検査により `given`、`using`、`implicit`、`extension`、および型クラスを展開する

Status: accepted

## 文脈

Scala 3 のライブラリ（`typelevel/cats`、`scalaz/scalaz`、`zio/zio` など）は、型クラスの辞書を `trait` と `given` または `implicit` 定義で表し、メソッド構文を `extension` または `implicit class` で拡張する。
しかし、現在の Scala 3 フロントエンド（`languages/scala3/src/lower.rs`）は型検査を持たず、`GivenDef` と `Extension` を未対応宣言として拒否し、`using` と `implicit` の引数節を通常の必須引数として扱う。

[ADR 0057](0057-type-checking-for-idris2-records-and-interfaces.md) は `languages/common/src/types.rs` に言語共通の型項、単一化、および制約解決器を導入し、[ADR 0061](0061-koka-type-directed-overloads-and-implicit-parameters.md) は Koka の多重定義と暗黙引数を型で選ぶ仕組みを決めた。
Scala 3 でも [ADR 0070](0070-scala3-classes-traits-and-patdef-lowering.md) で導入するクラスとトレイトを土台にしつつ、型に基づく暗黙引数解決と拡張メソッド展開、および SAM（単一抽象メソッド）変換を行わなければ、型クラスを使うコードを一切コンパイルできない。

この ADR は、`languages/common/src/types.rs` を活用して Scala 3 フロントエンドに型検査を導入し、`given`、`using`、`implicit`、コンテキスト境界、`extension`、`implicit class`、メソッド多重定義、プレースホルダ無名関数、および SAM 変換の展開規則を定める。

## 調査した事項

`languages/scala3/src/lower.rs`、`languages/common/src/types.rs`、および Scala 3 の 5 ライブラリ（1,087 ファイル）を調べた。

### 暗黙引数と `given` と `extension` の現状

`languages/scala3/src/lower.rs` には、次の四つの隙間がある。

- `lower_top_stat`（870 行）と `lower_object`（1314 行）は `GivenDef` と `Extension` を `unsupported declaration` にする。
- `extract_def_params`（3416 から 3433 行）と `clause_sizes`（370 から 375 行）は、`DefTermClause`（`Scala3.hpeg` 769 行）が `using` または `implicit` を持つかを区別せず通常の引数として数える。そのため、`cats/kernel/Band.scala:40` の `def apply[... A](implicit ev: Band[A]): Band[A]` を `Band[Int]` のように呼び出すと、[ADR 0063](0063-fix-silently-wrong-lowering-of-lambdas-arguments-and-active-patterns.md) の部分適用扱いになるか引数不足で破綻する。
- `lower_method_call`（2527 から 2546 行）は `charAt` と配列の `apply` だけを照合し、それ以外はレシーバをそのまま返す（2545 行）。`extension` メソッドも `implicit class` への暗黙変換も、同じ名前の多重定義メソッドの型別選択も行わない。
- `lower_simple_expr0`（2186 から 2266 行）は、プレースホルダ `_`（`Scala3.hpeg` 533 行の `'_' !IdChar`）を処理せず `unit()`（2265 行）を返す。そのため `Band.scala:45` の `def instance[A](cmb: (A, A) => A): Band[A] = cmb(_, _)` が意図したラムダおよび SAM 実装にならず、誤った値 `unit()` になる。

### 5 ライブラリでの出現と必要機能

5 ライブラリのソースには次の構文と解決規則が広く使われている。

- `implicit def`、`implicit val`、または `implicit class` は、`typelevel/cats` の 229/433 ファイル、`scalaz/scalaz` の 289/339 ファイル、`zio/zio` の 53/306 ファイル、`twitter/util` の 1/4 ファイル、`scalanlp/breeze` の 1/5 ファイルに出現する。
- コンテキスト境界 `[B: Monoid]`（`scalaz/Tree.scala:20`、`28` 行）と `implicitly[Order[A]]`（`cats/kernel/instances/SortedSetInstances.scala:105`、`scalaz/Lens.scala:599`）が多数使われている。
- Scala 3 の `given ... (using ...): ...`（`zio/=!=.scala:47` の `given neq[A, B](using NotGiven[A =:= B]): =!=[A, B]`）と `extension`（`izumi-reflect/.../FullDbInspector.scala:241`）も実コードに含まれている。
- 高階型パラメータ `F[_]`（`scalaz/Adjunction.scala:82` の `implicit def compositeAdjunction[F[_], P[_], G[_], Q[_]]`）と多重定義メソッド（引数型違いの同名 `def`）が中核をなす。
- `cats/kernel/instances/TupleInstances.scala:6-19` のように、トレイトの継承関係に沿って下位の優先度へ `implicit` 定義を分けるイディオム（`extends TupleInstances1`、あるいは `object Hashable extends LowPriorityHashable`、`Hashable.scala:27`）が広く使われる。

## 実装すること

### 双方向型検査と `languages/common/src/types.rs` 連携

下ろしの前に型推論と双方向型検査のパス（`languages/scala3/src/typeck.rs`）を新設し、`languages/common/src/types.rs` の `Ty`、`Subst`、`unify` を用いて式の型とレシーバ型を求める。

- `Type`（`Scala3.hpeg` 238 行）から `Ty` への写像において、高階型コンストラクタ（`F[A]` は `Ty::App(Ty::Var("F"), Ty::Var("A"))`）、多引数型構築子（`Map[K, V]` はカリー化された `Ty::App`）、型エイリアス（`TypeDef` の展開、循環参照は深度上限で停止）、および交差型 `A & B`（`A with B` を含む）を表現する。
- 型パラメータのコンテキスト境界 `[A: TC]`（`ContextBounds`、`Scala3.hpeg` 369 から 374 行）は、定義側の仮引数末尾（他の `using`/`implicit` 節の前）に暗黙引数 `using ev$N: TC[A]` を追加したものとして扱う。
- 関数のオーバーロード（同一クラスまたは同一モジュール内の同名で引数の数または型が異なる `def`）は、実引数の型と期待される戻り値型を単一化して一意に一致する候補を選び、候補が複数なら `ambiguous name`、候補がゼロなら `no overload` のエラーにする。
- 式の型を確定できない未実装構文に出会った箇所は [ADR 0057](0057-type-checking-for-idris2-records-and-interfaces.md) と同じく `Ty::Undetermined` とし、型に依存しない既存式はそのまま下ろし、暗黙引数解決やメソッド選択に型が必須な箇所だけ `cannot determine the type` を返す。

### `given` と `using` と `implicit` の探索と辞書展開

`GivenDef` および `implicit` 修飾付き定義（`implicit def`、`implicit val`、`implicit object`）を暗黙候補表へ登録し、`using` と `implicit` の引数節へ自動挿入する。

- 仮引数節の `using` または `implicit`（明示の `(using x)` が渡されない場合）および `summon[T]` と `implicitly[T]` に対して、求める型 `T` をキーに暗黙候補を探索する。
- 探索の優先順位は Scala 3 の規則に従い、第一に現在のレキシカルスコープの束縛と囲む `using`/`implicit` 引数、第二に同じモジュールと明示の `import`（`import M.given`、および Scala 2 互換の `import M.*` と `import M._` による `implicit`）、第三に求める型 `T` の型構築子と型引数のコンパニオンオブジェクトの定義（その継承親トレイトを含む）、とする。
- サブクラスや同スコープ内の優先度衝突は、具象定義を親の定義より優先し、より具体的な型（サブタイプまたは非汎用型）を優先する。同一優先度で複数候補が残った場合は `ambiguous given` のエラー、一致する候補が無い場合は `no implicit instance` のエラーにする。
- 選んだ `implicit def` または条件付き `given` がさらに `using`/`implicit` 引数を持つ場合、[ADR 0061](0061-koka-type-directed-overloads-and-implicit-parameters.md) と同じく深さ上限（既定 16 段）まで再帰的に解決する。
- `scala.util.NotGiven[T]` の解決時は、通常の探索で `T` の暗黙候補が見つからない場合に限りダミーの `NotGiven` 値を合成し、見つかった場合は `NotGiven` 探索を失敗させる。

### `extension` と `implicit class` の展開

`Extension` 構文（`Scala3.hpeg` 943 から 964 行）と `implicit class` を拡張メソッドとして下ろす。

- `extension [T...](using ...)(x: A)(using ...) def m(...)` は、レシーバ `x` を最初の値引数として受け取る通常の修飾付き関数へ変換して下ろし、同時にレシーバ型 `A` に対する拡張メソッド表へ登録する。
- `implicit class Ops(x: A) { def m(...) }` は、クラス `Ops` としての通常下ろしに加え、`Ops` のメソッド `m` を `A` に対する拡張メソッド候補としても登録する。
- メンバー選択 `e.m(args)` で `e` の型に通常のメンバー `m` が存在しない場合、レキシカルスコープ、`import`、および `e` の型や型引数のコンパニオンオブジェクトから型 `e` に単一化する `extension` または `implicit class` の `m` を探し、`m(e)(args)` または `new Ops(e).m(args)` へ書き換える。

### プレースホルダ無名関数（`_`）と SAM 変換

`_` によるプレースホルダ構文と SAM 変換を下ろしに組み込む。

- 式内のプレースホルダ `_`（`cmb(_, _)`、`_ + 1`、`_.x`）は、最も内側の括弧付き適用または式境界で、出現順に仮引数 `_ph0, _ph1, ...` を導入したラムダ式へ脱糖する。その際、既存のパターンやワイルドカード型、メソッド部分適用 `f _`（`SimpleExprTail` の `'_'`、`Scala3.hpeg` 548 行）とは構文規則の位置で区別する。
- 期待型が単一抽象メソッド 1 個だけを持つ `trait` または `abstract class` である位置に、関数リテラルまたはプレースホルダ式が現れた場合、[ADR 0070](0070-scala3-classes-traits-and-patdef-lowering.md) の無名クラス生成機構を使い、その単一抽象メソッドを実装する無名クラスインスタンスへ変換する。

## 実装しないこと

- Scala 3 の透明インライン（`transparent inline`）の型レベル返り値計算やコンパイル時マクロ（`scala.quoted`）による `given` 合成。
- 型レベル計算（`MatchType`、`Scala3.hpeg` 260 行）の完全評価、および依存関数型（`FunType` の依存変数参照）の検査。
- 暗黙の型変換（`Conversion[A, B]` や `implicit def a2b(a: A): B` によるメソッド呼び出し以外の箇所での自動変換）。ただし `implicit class` による拡張メソッド呼び出しは除く。
- `scala-library` と `scala3-library_3` 自体の暗黙インスタンス群（`Ordering`、`Numeric` など）の定義。これらは [ADR 0072](0072-scala3-standard-library-and-jdk-boundary.md) で提供する。

## 型とデータ構造

`languages/common/src/names.rs` または Scala 3 のインターフェース拡張に、暗黙候補と拡張メソッドのメタ情報を保持する構造を追加する。

```rust
/// NameEnv へ載せる Scala 3 暗黙候補（given / implicit def / implicit val）
pub struct ImplicitCandidate {
    pub symbol: String,
    pub is_given: bool,          // Scala 3 `given` か Scala 2 `implicit` か
    pub type_params: Vec<String>,
    pub context: Vec<Constraint>,// using / implicit 制約
    pub result_ty: Ty,           // 提供する型
    pub owner_priority: usize,   // 継承深さによる優先度
}

/// 拡張メソッド候補（extension / implicit class）
pub struct ExtensionCandidate {
    pub method_name: String,
    pub target_symbol: String,
    pub receiver_ty: Ty,
    pub type_params: Vec<String>,
    pub implicit_params: Vec<Constraint>,
    pub value_params: Vec<Ty>,
    pub return_ty: Ty,
    pub via_wrapper_ctor: Option<String>, // implicit class の場合ラッパー構築子
}
```

## 不変条件

- `I1`: `given` と `using`、および `implicit` 定義と `[T: C]` コンテキスト境界は、明示引数を与えない呼び出しでスコープまたはコンパニオンから一致する辞書を合成して渡す。
- `I2`: 条件付き `given (using ...)` と `implicit def` は、前提制約を再帰的に解決する。
- `I3`: 同じスコープ優先度で複数の暗黙候補が一致する場合は `ambiguous given`（または `ambiguous implicit`）のエラーに、候補が無い場合は `no implicit instance` のエラーになる。
- `I4`: `extension` メソッドと `implicit class` メソッドは、レシーバ型に固有メソッドが無い場合に型の一致で選択されて呼ばれる。
- `I5`: プレースホルダ構文（`_ + 1`、`f(_, _)`、`_.x`）は、出現順に束縛された無名関数として評価される。
- `I6`: 単一抽象メソッドを持つトレイト型を期待する箇所のラムダまたはプレースホルダ式は、そのトレイトのインスタンスとして実装を呼べる。
- `I7`: `NotGiven[T]` は、`T` の暗黙候補が存在しないときだけ解決し、存在するときは解決に失敗する。
- `I8`: 既存の E2E テストと [ADR 0070](0070-scala3-classes-traits-and-patdef-lowering.md) のテストは、プログラムを変えずに同じ出力を出す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `trait Ord[A] { def cmp(x: A, y: A): Int }; given Ord[Int] with { def cmp(x: Int, y: Int) = x - y }; def max[A: Ord](a: A, b: A): A = if summon[Ord[A]].cmp(a, b) >= 0 then a else b; println(max(10, 42))` | `42` | `I1` |
| `case class Box[A](v: A); given [A](using o: Ord[A]): Ord[Box[A]] with { def cmp(x: Box[A], y: Box[A]) = o.cmp(x.v, y.v) }; println(summon[Ord[Box[Int]]].cmp(Box(43), Box(1)))` | `42` | `I2` |
| 同じモジュールに二つの `given Ord[Int]` を置き `summon[Ord[Int]]` | `ambiguous given` | `I3` |
| `Ord[String]` が無い状態で `summon[Ord[String]]` | `no implicit instance` | `I3` |
| `extension (x: Int) def plusOne: Int = x + 1; println(41.plusOne)` | `42` | `I4` |
| `implicit class RichInt(x: Int) { def mul2: Int = x * 2 }; println(21.mul2)` | `42` | `I4` |
| `def apply2(f: (Int, Int) => Int): Int = f(40, 2); println(apply2(_ + _))` | `42` | `I5` |
| `trait Comb { def comb(a: Int, b: Int): Int }; def inst(c: Comb): Int = c.comb(40, 2); println(inst(_ + _))` | `42` | `I5`, `I6` |
| `given Int = 1; def f(using NotGiven[String]): Int = 42; println(f)` | `42` | `I7` |
| `given String = "a"; def f(using NotGiven[String]): Int = 42; println(f)` | `no implicit instance` | `I7` |

## 受けいれ条件

- `A1`: 境界の表の各行のテストがネイティブと Wasm の両方で通る。
- `A2`: 既存のテストおよび [ADR 0070](0070-scala3-classes-traits-and-patdef-lowering.md) のテストがすべて通り、[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) のうち `GivenDef` と `Extension` を未対応宣言の例にしていたテストは、この ADR の期待へ置き換える。
- `A3`: `typelevel/cats` の `Band.scala`、`Semigroup.scala`、`Comparison.scala`、および `zio/zio` の `=!=.scala` 相当の型クラス構文を含む再検査を実施し、結果を `docs/research/` に記録する。

## テスト設計

`languages/scala3/tests/` に `adr0071.rs` を作成し、境界の表の各行に対応するテストを `adr0071_i1_...` の形式で先に記述して失敗を確認してから実装する。
`I1` から `I7` の実行テストは `assert_e2e_wasm_and_native` で両ターゲットを検証する。
`A3` はリリースビルドした `mimoid-scala3` を手で実行して検証する。

## トレードオフ

[ADR 0057](0057-type-checking-for-idris2-records-and-interfaces.md) の `languages/common/src/types.rs` を流用する設計により、型単一化と辞書解決の土台を言語間で共有できる。
一方で、Scala 3 固有のルール（コンパニオンオブジェクトの暗黙スコープ探索、継承優先順位、高階型部分単一化、`NotGiven` の否定解決、`extension` 展開）は `languages/scala3/src/typeck.rs` に追加する必要がある。

暗黙の型変換（`Conversion[A, B]`）一般を実装対象から外す選択は、任意の式位置で暗黙変換を挿入する探索の爆発と型推論の曖昧化を避けるためである。
5 ライブラリの主要な利用形態は型クラス辞書と `implicit class` による拡張メソッドに集中しており、一般の暗黙変換を外しても実用上の支障は小さい（推測）。

## 参考文献

- [ADR 0051: 言語のフロントエンドで、下ろせない宣言を黙って捨てずにエラーにする](0051-report-unsupported-declarations-in-language-frontends.md)
- [ADR 0057: 型の検査を言語のフロントエンドの共通の部品にし、Idris 2 の `record` と `interface` を型で下ろす](0057-type-checking-for-idris2-records-and-interfaces.md)
- [ADR 0061: Koka のフロントエンドで、型の検査により多重定義と暗黙の引数を選ぶ](0061-koka-type-directed-overloads-and-implicit-parameters.md)
- [ADR 0063: Koka の後置の引数、Scala 3 の複数の引数の並び、F# の能動パターンの下ろしの不具合を直す](0063-fix-silently-wrong-lowering-of-lambdas-arguments-and-active-patterns.md)
- Scala 3 Reference, "Contextual Abstractions"（`given`、`using`、Extension Methods、SAM conversion、Context Bounds）
- 調べた版: tett23/mimoid `42f96f8` の `languages/common/src/types.rs`、`languages/scala3/src/lower.rs`、`languages/scala3/grammar/Scala3.hpeg`、および `/private/tmp/claude-501/s/969936789140/scratchpad/libs/scala/` の各ファイル（`Band.scala:40,45`、`SortedSetInstances.scala:105`、`Tree.scala:20,28`、`Adjunction.scala:82`、`=!=.scala:47`）
