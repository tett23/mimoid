# ADR 0359: Scala 3 の多重定義を区別し、補助コンストラクタと配列コピーを下ろす

Status: accepted-pending

## 文脈

同じ名前の定義を区別できないと、Scala 3 のファイルから MCOR が生成されても、実行できるコードを作れない。
[ADR 0071](https://github.com/tett23/mimoid/blob/1726b9d46b54f0a10393ddb0f71582c25d02cdf0/docs/adr/0071-scala3-given-using-extension-and-typeclass-resolution.md) は引数の数と型で候補を選ぶ契約を定めた。
[ADR 0070](https://github.com/tett23/mimoid/blob/1726b9d46b54f0a10393ddb0f71582c25d02cdf0/docs/adr/0070-scala3-classes-traits-and-patdef-lowering.md) は補助コンストラクタの委譲を定めた。
この ADR は、両方の契約を記号の割り当てから実行まで通すための条件を補う。

JDK の関数の名前が未解決となる場合は、Scala の宣言の選択とは別に扱う。
[ADR 0072](https://github.com/tett23/mimoid/blob/1726b9d46b54f0a10393ddb0f71582c25d02cdf0/docs/adr/0072-scala3-standard-library-and-jdk-boundary.md) の境界に、今回観測した `System.arraycopy` の契約を足す。

## 調査した事項

Play Framework の固定版では、異なる引数型を取る二つの `Accepting.unapply` が一つの記号になった。
MCOR 生成は終了値 0 で、オブジェクト生成は二重定義で終了値 1 だった。
同様の `String` と `Int` の最小例では Scala 3.5.0 が両方を選び分け、`true`、`false` を出力した。

補助コンストラクタを含む `class Aux(val number: Int) { def this() = this(37) }` と、補助コンストラクタを除いた同名の入力は、いずれも終了値 0 で同じ 1,609 バイトの MCOR を生成した。
呼び出し元の `new Aux().number` を足しても MCOR は生成されたが、実行形式の生成は `Aux__new` の引数個数の不一致で終了値 1 だった。
Scala 3.5.0 は呼び出しを実行して `37` を出力した。

cats-effect の固定版の `ArrayStack.scala` は、単独では 19 行目の `PlatformStatics` が未解決だった。
`PlatformStatics.scala` と JVM 用の `Platform.scala` を同梱すると、87 行目の `System.arraycopy` が未解決だった。
コピー元とコピー先は `Array[AnyRef]` である。
どちらも `--emit mcor` の終了値は 1 だった。
この結果は、同梱モジュールの探索と JDK の関数の提供を別々に確かめる根拠になる。

## 実装すること

### 多重定義の記号

一つの所有者の下に同じ名前の複数の定義があれば、各宣言に異なる記号を割り当てる。
所有者は、定義のモジュール、クラス、またはオブジェクトとする。
候補の表には所有者、ソース名、仮引数の型と引数リストの並びを保持する。
同じ入力ファイルを並べ替えても、同じ宣言には同じ記号を割り当てる。
多重定義を持たない公開名の記号は、[ADR 0281](https://github.com/tett23/mimoid/blob/1726b9d46b54f0a10393ddb0f71582c25d02cdf0/docs/adr/0281-give-every-source-name-its-own-symbol.md) の規則を適用する。

呼び出し、パターンからの抽出子の利用、型辞書を受け取る派生関数は、選択された宣言の記号を使う。
呼び出しを別ファイルから行う場合も、公開した候補と同じ記号を使う。
候補が選べない場合は、曖昧か合う候補が無いかをソース位置の診断に出す。
対応外の形の宣言や呼び出しは、その位置に非対応の診断を出す。

### 補助コンストラクタ

補助コンストラクタを、同じクラスの先行するコンストラクタへ委譲する独立の構築関数として下ろす。
`new C(args)` と補助コンストラクタ先頭の `this(args)` は、引数から選ばれたコンストラクタを呼ぶ。
委譲先が生成した一つのインスタンスに対して、委譲から戻った後に補助コンストラクタの本体の残りを順に実行する。
曖昧な委譲、該当する委譲先が無い呼び出し、対応外の宣言は、それぞれのソース位置で MCOR 生成前に拒む。

### JDK の配列コピー

`java.lang.System.arraycopy` と、同じ JDK のシンボルに解決される `System.arraycopy` を、mimoid が表現できる同じ要素型の一次元配列について提供する。
引数を左から一度ずつ評価し、コピー元とコピー先の範囲をコピー前に検査する。
同じ配列で範囲が重なる場合は、書き込み前のコピー元の値を使う。
`null` の参照は `java.lang.NullPointerException` を投げる。
負の位置や長さと範囲外のコピーは `java.lang.IndexOutOfBoundsException` として捕捉できる例外を投げる。
検査で失敗した場合は、コピー先を変更しない。

異なる要素型や、静的に対象の配列の表現を決められない呼び出しには、ソース位置に非対応の診断を出す。
JDK の型階層と実行時の配列共変性に依存する `ArrayStoreException` や、異なる参照要素型間の途中までのコピーは別の決定で扱う。

## 実装しないこと

ライブラリの依存探索、テストの起動、外部依存の取得は、[ADR 0357](0357-run-pinned-popular-library-test-suites.md) と [ADR 0358](0358-build-upstream-test-dependency-graphs.md) の範囲とする。
Play Framework、cats-effect、Cats の全テストのビルドや通過は、この変更の受けいれ条件に含めない。

## 不変条件

- `I1`: 有効な同名の宣言を一緒に下ろしたとき、それぞれに別の安定した記号があり、各呼び出しが選んだ宣言と同じ記号を使う。
- `I2`: 対応する宣言を一つに決められない呼び出しは、ソース位置の診断で MCOR 生成前に止まる。
- `I3`: 補助コンストラクタを呼ぶたび、委譲先の初期化と各委譲元の残りの文は一つのインスタンスに対して一度ずつ実行される。
- `I4`: 有効な配列コピーが完了したとき、指定したコピー先範囲にコピー前のコピー元の値が入り、範囲外の値は変わらない。
- `I5`: 対応範囲の `arraycopy` が `null` や範囲の検査で失敗したとき、例外が発生し、コピー先の要素は変わらない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 同じ所有者の `unapply(String)` と `unapply(Int)` を別ファイルから呼ぶ | 記号が二つあり、両方を選び分ける | `I1` |
| 一意に合う候補が無い呼び出し | 呼び出し位置の診断、終了値 1 | `I2` |
| `new Aux()` が `this(37)` に委譲する | `number` が 37 になる | `I3` |
| 主コンストラクタと補助コンストラクタ二段がそれぞれ値を記録する | 主、内側、外側の順に各一回記録する | `I3` |
| 長さ 0、または配列の終端にちょうど収まるコピー | 長さ 0 なら書き込まず、収まる範囲はコピーする | `I4` |
| 左右どちらかにずれた同一配列内の重なり | コピー前の値が対応する位置に入る | `I4` |
| 一要素だけ範囲外、負の長さ、または `null` | 対応する例外を投げ、コピー先の値を維持する | `I5` |

## 受けいれ条件

- `A1`: 二つの `unapply` と両方を呼ぶ最小例でオブジェクトを生成でき、実行結果が Scala 3.5.0 の `true`、`false` と一致する。
- `A2`: 補助コンストラクタの最小例を実行して `37` を得る。下ろした関数の一覧に、主コンストラクタと補助コンストラクタがそれぞれ存在する。
- `A3`: `Array[AnyRef]` と `Array[Int]` の最小例で、正常なコピーと重なりの結果が Java 21 の対応する例と一致し、範囲外は双方で `java.lang.IndexOutOfBoundsException` として捕捉できる。

## テスト設計

`languages/scala3/tests/adr0359.rs` で、`adr0359_i1_a1_overloads_keep_symbols` により公開記号と実行結果を確かめる。
`adr0359_i2_reports_unmatched_overload` と `adr0359_i3_a2_delegates_in_order` で、診断の位置と初期化の順を確かめる。
`adr0359_i4_i5_a3_copies_arrays_like_java` で、表の各入力に対する要素の並びと例外を確かめる。
実行する例は最適化の有無を切り替え、ネイティブと Wasm で同じ出力を確かめる。

## トレードオフ

宣言と記号を対応させると、候補選択とオブジェクト生成を個別に検証できる。
その分、インターフェースを書き出す処理と、呼び出しを下ろす処理が同じ候補の識別情報を引き継ぐ必要がある。
配列コピーの対応範囲を既存の配列表現に限ると、境界を明示したまま、観測した `ArrayStack` の呼び出しを検査できる。

## 参考文献

- [ライブラリ調査の記録](../research/2026-12-26-popular-library-build-failures.md) の「Scala 3 の依存解決と補助コンストラクタ」。
- Play Framework、[`5d7c6701` の RequestExtractors.scala](https://github.com/playframework/playframework/blob/5d7c670191790493558459a518dcd285a904398f/core/play/src/main/scala/play/api/mvc/RequestExtractors.scala#L60-L62)。
- Typelevel、[cats-effect `afba1513` の ArrayStack.scala](https://github.com/typelevel/cats-effect/blob/afba15130295eabd94cfebfbbc02471f5416e7f4/core/jvm-native/src/main/scala/cats/effect/ArrayStack.scala#L87)。
- Scala Documentation、[Auxiliary Class Constructors](https://docs.scala-lang.org/overviews/scala-book/classes-aux-constructors.html) と [SID-1 の候補選択](https://docs.scala-lang.org/sips/named-and-default-arguments.html#overloading-resolution)。
- Oracle、[Java SE 21 の System.arraycopy](https://docs.oracle.com/en/java/javase/21/docs/api/java.base/java/lang/System.html#arraycopy(java.lang.Object,int,java.lang.Object,int,int))。
