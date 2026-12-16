# ADR 0070: Scala 3 のフロントエンドで、`class`、`trait`、`val` と `var` の定義、および本体付き `enum` を下ろす

Status: accepted

## 文脈

Scala 3 のフロントエンドは、最上位の `def`、`object`、`package` の塊、および本体を持たない `case class` と `enum` の構築子だけを下ろす（[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md)、[ADR 0056](0056-nested-modules-and-namespaces-in-language-frontends.md)）。
本体に定義を持つ `class` や `trait`（`ClassDef`）、最上位と `object` 本体の `val` や `var`（`PatDef`）、および本体に `def` を持つ `enum`（`EnumDef`）は、`unsupported declaration` のエラーで止まる。

しかし、実際の Scala 3 ライブラリでは、ほぼすべてのファイルが `trait`、`class`、`val`、および `var` を使って抽象データ型、モジュール定数、および継承関係を表現している。
これらの宣言を下ろせない限り、既存のライブラリは先頭の数ファイルを通過することすらできない。

この ADR は、Scala 3 のフロントエンドに、`class`、`trait`、無名クラス、オブジェクトの継承、`val` と `var` の定義、および本体付き `enum` の下ろしを足す。
`given`、`using`、`implicit`、および `extension` の解決は、この下ろしを土台とする後続の [ADR 0071](0071-scala3-given-using-extension-and-typeclass-resolution.md) に回す。

## 調査した事項

`languages/scala3/src/lower.rs` と `languages/scala3/grammar/Scala3.hpeg`（コミット `42f96f8`）、および Scala 3 の 5 ライブラリ（合計 1,087 ファイル）を調べた。

### 現在の下ろしの不足箇所

`languages/scala3/src/lower.rs` の不足は、次の四つに分かれる。

- `lower_top_stat`（849 から 873 行）と `lower_object`（1288 から 1342 行）は、`ensure_registration_only`（3335 から 3360 行）を使い、本体に `EnumCase`、`Import`、`EndMarker` 以外の文を持つ `ClassDef` と `EnumDef` を拒否する。さらに `lower_top_stat` と `lower_object` は `Def` の中の `PatDef`（`val` と `var`）もすべて拒否する。
- `class_ctor`（447 から 454 行）と `register_case_class`（884 から 896 行）は、本体を持たない通常の `class` と `trait` まで `case class` と同じ構築子として登録しており、`InheritClauses`（`Scala3.hpeg` 969 から 970 行）と `SelfType`（同 995 から 996 行）を読み飛ばす。
- `lower_simple_expr0`（2192 から 2233 行）は、`NewBody`（無名クラス `new Trait { ... }` やコンストラクタ引数付きの `new C(a)`）のうち、`Array` 以外で構築子が見つからない場合に、最初の引数または `int(1)` を返すだけで、無名クラスのメソッド定義を下ろさない。また `this` と `super`（2259 から 2261 行）は `var("this")` を出すだけで、レシーバの束縛を持たない。
- ブロック内の `PatDef`（1458 から 1509 行）は、`ids.first()` だけを見る（1476 行）ため、複数識別子（`val a, b = 1`）や `Pattern2`（`val (a, b) = p`、`Scala3.hpeg` 876 行）の他の束縛を捨てる。

### 実際のライブラリでの現れ方

選んだ 5 ライブラリ（`typelevel/cats`、`scalaz/scalaz`、`zio/zio`、`twitter/util`、`scalanlp/breeze`）の実行と構文出現数は次のとおりである。

- `twitter/util`（4 ファイル）は `ConsistentHashingDistributor.scala:14:7` の `ClassDef` で、`scalanlp/breeze`（5 ファイル）は `TypeRelations.scala:7:15` の `PatDef`（`object &:&` 内の `private val inst`）で停止した。
- 先頭 15 ファイルの組では、`typelevel/cats` が `Band.scala:30:7` の `ClassDef`、`scalaz/scalaz` が `APair.scala:21:23` の `ClassDef`、`zio/zio` が `DebugProperties.scala:39:13` の `PatDef` で停止した。
- 静的検索では、`class` または `trait` が `cats` の 350/433、`scalaz` の 328/339、`zio` の 169/306、`util` の 4/4、`breeze` の 2/5 ファイルに現れる。`val` または `var` のメンバー定義はそれぞれ 209、191、216、3、3 ファイルに現れる。
- `cats/kernel/Comparison.scala:27-59` は、主コンストラクタに `val` フィールドを持つ `sealed abstract class Comparison`、親のコンストラクタへ引数を渡す `case object GreaterThan extends Comparison(1, 1.0)`、`object` 内の `private val`、および交差した無名クラス `new Eq[Comparison] with Monoid[Comparison] { ... }` を同じファイルに含む。
- `cats/kernel/Band.scala:30-46` と `Semigroup.scala:35-80` は、`trait` の具象メソッドと抽象メソッド、`override protected[this] def`、`SelfType`（`{ self => ... }`）、および `object Band extends SemigroupFunctions[Band]` のような `object` による継承を含む。

## 実装すること

### クラスとトレイトの表現と継承

`class`、`abstract class`、`sealed class`、`trait`、および無名クラス（`NewBody`）を、インスタンスデータ構造と線形化されたメソッド表（vtable）として下ろす。

- クラスおよび無名クラスのインスタンスは、先頭フィールドにクラスごとのメソッド表（メソッド関数へのクロージャまたは固定タグ付きディスパッチ対象）を持ち、続くフィールドに自身と親クラスの主コンストラクタ引数および本体で定義した `val` と `var` フィールドを順に並べた構築子値として表現する。`var` フィールドと `var` コンストラクタ引数は `PrimOp::RefNew` の可変セルに格納する。
- クラスの継承（`InheritClauses` の `extends C(args...) with T1 with T2`）は、Scala のトレイト線形化（C3 に準ずる右から左の線形化）に従って親クラスと親トレイトを並べ、最も具体的な実装（`override` を含む）をそのクラスのメソッド表へ登録する。親クラスへ渡す実引数は、子の初期化関数の冒頭で親の初期化手順を順に実行してフィールドを埋める。
- メソッド本体は、先頭引数として `this`（`SelfType` の別名があればその名前でも束縛する）を受け取る関数 `<完全なモジュール名>__<クラス名>__<メソッド名>` として下ろす。メソッド呼び出し `obj.m(args)` は、`obj` の型の解決または動的ディスパッチ（インスタンスのメソッド表からスロットを引く、または具象クラスが静的に確定していれば直接呼び出す）で解決する。
- `super.m(args)` は、線形化順において現在のクラスまたはトレイトの直前に位置する親の具象実装への静的呼び出しとして下ろす。
- 補助コンストラクタ（`DefDef` の `def this(...)`）は、委譲先のコンストラクタを呼んだ後に残りの文を実行する構築関数として下ろす。

### `object` の継承と `case object`

`object` および `case object` の `InheritClauses`（`object Band extends SemigroupFunctions[Band]`、`case object GreaterThan extends Comparison(1, 1.0)`）を下ろす。

- `object` の本体を調べる前処理と `NameEnv` 収集において、継承元のクラスとトレイトから継承した公開および非公開のメソッドとフィールドを、その `object` のメンバーとして解決できるようにする。継承元で上書きされていない具象メソッドは、この `object` のシングルトン値（空または初期化済みセル）を `this` として継承元のメソッドへ委譲する。
- `case object` は 0 引数または親のコンストラクタ引数を初期化したシングルトン値として構築し、パターン照合の定数構築子としても使えるようにする。

### `PatDef`（`val`、`var`、`lazy val`、パターン分解）

最上位、`object` 本体、`class` と `trait` 本体、およびブロック内の `PatDef` を下ろす。

- `object` 本体および最上位の `val x = e` と `var y = e` は、[ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md) の Koka の最上位 `val` と同様に、入口（`main`）を持つプログラムでは `main` 実行前にモジュールの依存順と宣言順で一度だけ初期化し、`tail-resumptive` ハンドラーまたはモジュール初期化セルを通じて読み書きする。`var` は可変セル（`RefNew`、`RefGet`、`RefSet`）で表現する。
- 初期化が循環しうる `lazy val x = e` は、未評価か評価済みかを保持するセル（`None` と `Some(v)` 相当）と、`e` を評価して書き戻す関数で下ろす。
- `PatDef` の左辺が複数識別子（`val a, b = e`）または `Pattern2`（`val (a, b) = p`、`val CaseClass(x, y) = p`）である場合、右辺を一度だけ評価して全識別子を順に束縛する（パターン分解には `compile_pat_arms` を使う）。
- 具体的な式を持たない抽象 `val` と抽象 `var`（`trait` や `abstract class` の `val x: Int`）は、本体を持たない抽象メソッドと同じく、子クラスが上書きする仮想アクセサとしてスロットだけを確保する。

### 本体付き `enum`（`EnumDef`）

本体に `def` や `val` を持つ `enum` は、各 `EnumCase` を構築子として登録した上で、各ケースが共通の親 `enum` 型を継承する閉じたクラス階層として扱い、本体の `def` と `val` を全ケースから呼べるメソッドとして下ろす。

## 実装しないこと

- `given`、`using`、`implicit`、`extension`、SAM 変換、および型クラスの辞書展開。これらは後続の [ADR 0071](0071-scala3-given-using-extension-and-typeclass-resolution.md) で扱う。
- `scala-library`（2.13）と `scala3-library_3` の標準ライブラリクラス群（`Product`、`Serializable`、コレクションなど）の定義。これらは [ADR 0072](0072-scala3-standard-library-and-jdk-boundary.md) で扱う。標準ライブラリの未実装トレイトを `extends Any with Serializable` のように継承する箇所は、標準ライブラリの境界が整うまで既知のマーカー親トレイトとして空で読み飛ばすか [ADR 0072](0072-scala3-standard-library-and-jdk-boundary.md) で提供する。
- Java リフレクション、`getClass`、実行時型情報 `ClassTag`、および多重ディスパッチの動的リロード。
- 初期化順の厳密な JVM 静的初期化子再現（循環参照時の `null` や `uninitialized` 観測）。循環初期化は未定義とせず、必要時はエラーまたは [ADR 0019](0019-general-letrec-and-updatable-thunks.md) の循環サンク停止と整合させる。

## 型とデータ構造

`languages/common/src/names.rs` の `NameKind` と `languages/scala3/src/lower.rs` の環境に、クラスとフィールドと仮想スロットの情報を足す。

```rust
/// クラスとトレイトの継承およびメンバーの静的記述（collect_interface で収集し NameEnv へ渡す）
pub struct ScalaClassMeta {
    pub symbol: String,
    pub is_trait: bool,
    pub parents: Vec<String>,        // 線形化前の直接親（qualified symbol）
    pub fields: Vec<(String, bool)>, // (フィールド名, mutable か)
    pub methods: Vec<String>,        // 仮想スロット順のメソッド名
    pub sam_method: Option<String>,  // SAM 単一抽象メソッド名
}
```

インスタンス値の実行時表現は、最初のフィールドに vtable（メソッド関数のクロージャ配列またはスロット別タグ付き関数群）、残りのフィールドにコンストラクタ引数と `val`/`var` フィールドを持つ `FrontendExpr::MakeCon` とする。

## 不変条件

- `I1`: `class` または `trait` に定義したメソッド（`override` と `super` 呼び出しを含む）は、レシーバの実行時のクラスに対応する実装を呼ぶ。
- `I2`: `new C(args)` および無名クラス `new T { def ... }` は、指定した親のコンストラクタ引数とオーバーライドを反映したインスタンスを返す。
- `I3`: 同じオブジェクトを継承した複数の `trait` は、Scala のトレイト線形化（右の親が優先）の順でメソッドと `super` 呼び出しを解決する。
- `I4`: `object` の `extends T` は、上書きされない `T` のメソッドをその `object` の公開メソッドとして呼べる。
- `I5`: 最上位と `object` 内の `val` は、プログラム開始時に一度だけ評価され、参照のたびに再評価されない。`var` は代入で更新された値を返す。
- `I6`: `lazy val` は、一度も参照されなければ評価されず、二度参照されても右辺を一度だけ評価する。
- `I7`: `val (a, b) = e` と `val x, y = e` は、すべての束縛変数へ値を割り当てる。
- `I8`: 本体に `def` を持つ `enum` は、すべての `case` の値に対して本体のメソッドを呼べる。
- `I9`: 既存の E2E テストと [ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) のうち対象外の宣言（`GivenDef`、`Extension`）に関する振る舞いは変わらない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `class C(x: Int) { def get: Int = x }; println((new C(42)).get)` | `42` | `I1`, `I2` |
| `trait A { def f: Int = 1 }; class B extends A { override def f: Int = super.f + 41 }; val a: A = new B; println(a.f)` | `42` | `I1`, `I3` |
| `trait Base { def x: Int }; trait L extends Base { def x: Int = 1 }; trait R extends Base { override def x: Int = 42 }; class D extends L with R; println((new D).x)` | `42` | `I3` |
| `val o = new Base { def x: Int = 42 }; println(o.x)` | `42` | `I2` |
| `trait T { def f(x: Int): Int = x + 1 }; object O extends T; println(O.f(41))` | `42` | `I4` |
| `object O { var c = 0; val v = { c += 1; 40 }; def f: Int = v + c }; println(O.f + O.f - 40)` | `42` | `I5` |
| `object O { var n = 0; lazy val x = { n += 1; 42 }; def f: Int = x + x - x }; println(O.f); println(O.n)` | `42`、`1` | `I6` |
| `val (a, b) = (40, 2); val x, y = 1; println(a + b)` | `42` | `I7` |
| `enum E { case A, B; def code: Int = this match { case A => 40 case B => 2 } }; println(E.A.code + E.B.code)` | `42` | `I8` |
| `given x: Int = 1` と `extension (n: Int) def d = n` | 引き続き `unsupported declaration` | `I9` |

## 受けいれ条件

- `A1`: 境界の表の各行のテストがネイティブと Wasm の両方で通る。
- `A2`: 既存の `languages/scala3` のテストがすべて通る。[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) のテストのうち `ClassDef`、`PatDef`、および `EnumDef` を未対応宣言の例にしていたテストは、この ADR の期待（下ろせること）へ置き換え、未対応のまま残る宣言の検査は `GivenDef` と `Extension` で維持する。
- `A3`: Scala 3 の 5 ライブラリと部分入力（`ConsistentHashingDistributor.scala`、`TypeRelations.scala`、`Band.scala`、`APair.scala`、`DebugProperties.scala`）を再実行し、`ClassDef`、`PatDef`、`EnumDef` による `unsupported declaration` が最初のエラーになる件数を `docs/research/` に記録する。

## テスト設計

`languages/scala3/tests/` に新しいテストファイル `adr0070.rs` を作成し、境界の表の各行を `adr0070_i1_...` の命名で先に追加して失敗を確かめてから実装する。
`I1` から `I8` はネイティブおよび Wasm の両方で実行出力を検証し、`I9` は既存の `e2e.rs`、`adr0060.rs`、`adr0063.rs` の全件通過で確認する。
`A3` はリリースビルドした `mimoid-scala3` を手で実行して検証する。

## トレードオフ

インスタンスに vtable 構造体を持たせる方式は、メソッド表の構築コストとクロージャ間接呼び出しを増やす。
一方で、サブタイプ多相（`val a: A = new B; a.f`）やトレイト合成（`new Eq with Monoid`）を型消去後も正しくディスパッチでき、後から静的単一化で既知レシーバの直接呼び出しへ最適化する余地を残す。

最上位の `val` を起動時一括評価にする設計は、[ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md) と揃っており、参照のたびに副作用が再実行される誤りを防ぐ。
代わりに、`object` 間の初期化順を依存トポロジカル順で整列する前処理が必要になる。

## 参考文献

- [ADR 0019: 一般の相互再帰 letrec と更新可能サンクの降下](0019-general-letrec-and-updatable-thunks.md)
- [ADR 0051: 言語のフロントエンドで、下ろせない宣言を黙って捨てずにエラーにする](0051-report-unsupported-declarations-in-language-frontends.md)
- [ADR 0056: OCaml、F#、Idris 2、Scala 3 のフロントエンドで、入れ子のモジュールと名前空間を下ろす](0056-nested-modules-and-namespaces-in-language-frontends.md)
- [ADR 0058: Koka の標準のライブラリを Koka のソースから下ろし、`extern` を mimoid の組み込みの演算に置き換え、最上位の `val` を下ろす](0058-koka-standard-library-from-source-and-top-level-values.md)
- Scala 3 Reference, "Trait Parameters" と "Class Linearization"
- 調べた版: tett23/mimoid `42f96f8` の `languages/scala3/src/lower.rs`、`languages/scala3/grammar/Scala3.hpeg`、および `/private/tmp/claude-501/s/969936789140/scratchpad/libs/scala/` の各ライブラリ（`ConsistentHashingDistributor.scala:14`、`TypeRelations.scala:7`、`Band.scala:30-46`、`Comparison.scala:27-59`、`Semigroup.scala:35-80`、`APair.scala:21`、`DebugProperties.scala:39`）
