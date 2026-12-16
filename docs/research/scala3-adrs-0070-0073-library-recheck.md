# Scala 3 フロントエンド拡充と境界設定採択実装後のライブラリ再検証

## 概要

本調査は、[ADR 0070](../adr/0070-scala3-classes-traits-and-patdef-lowering.md)、[ADR 0071](../adr/0071-scala3-given-using-extension-and-typeclass-resolution.md)、[ADR 0072](../adr/0072-scala3-standard-library-and-jdk-boundary.md)、および [ADR 0073](../adr/0073-scala3-parser-budget-and-java-library-replacement.md) の実装後に、従来の Scala 3 ライブラリマニフェストと純粋 Scala 3 の差し替え候補 10 ライブラリをリリース版 `mimoid-scala3`（`--emit mcor`）で再実行した結果を記録する。

計測の結果、次の 4 点を確認した。

1. `100 KB` 反復 Scala 3 ソース（`102,400 B` 以上）の単独構文解析と下ろしについて、[Scala 3 予算一覧](../scala3/budgets.md) の実測値は CPU 時間 `23,530 ms`（上限 `45,000 ms` 以下）および最大 RSS `1,050 MiB`（上限 `1,536 MiB` 以下）となり、`budget-check` を通過した。
2. `typelevel/cats` の `Band.scala`（`cpu=1.26 s`、最大 RSS `118.3 MiB`）、`scalanlp/breeze` の `TypeRelations.scala`（`cpu=1.21 s`、最大 RSS `98.5 MiB`）と `expand.scala`（`cpu=1.20 s`、最大 RSS `102.8 MiB`）、および `scala/scala-parser-combinators` の `Position.scala`（`cpu=2.34 s`、最大 RSS `118.8 MiB`）が構文エラーも未解決エラーも出さずに `mcor` 出力まで完了した。
3. [ADR 0072](../adr/0072-scala3-standard-library-and-jdk-boundary.md) の境界判定により、`scalanlp/breeze` の `AssertImpl.scala` は `unsupported macro construct`（`Quoted`）で、`com-lihaoyi/pprint` の `PPrinter.scala` は `unsupported stdlib or jdk symbol`（`Console.out`）で明示停止した。
4. 本体および推移的 Scala 依存に `.java` ファイルも外部 Java パッケージ依存も含まない純粋 Scala 3 ライブラリ 10 件（`typelevel/cats`、`scalaz/scalaz`、`circe/circe`、`optics-dev/Monocle`、`typelevel/kittens`、`typelevel/cats-parse`、`typelevel/squants`、`fthomas/refined`、`scala/scala-parser-combinators`、`com-lihaoyi/pprint`）を選定し、全 10 件で構文解析タイムアウト無し（単体 `1.32 s` から `4.51 s` CPU、5 ファイル一括 `3.94 s` から `9.25 s` CPU）の完走を確認した。

## 計測環境と再現条件

- 対象コミット: `06fb89e`（ブランチ `subagent-Scala-3-Library-Agent-self-14eece61`）
- 実行バイナリ: `languages/scala3/target/release/mimoid-scala3`（`cargo build --manifest-path languages/scala3/Cargo.toml --release --locked`）
- GHC ランタイム設定: `GHCRTS="-A4m -c"`
- 計測コマンド: 予算は `budget-check --measure-to /tmp/scala3-budget.out docs/scala3/budgets.md` と `budget-check --dry-run --fail-on-violation docs/scala3/budgets.md`、ライブラリ再実行は各呼び出しにサブプロセス上限時間（単体 150 秒、バッチ 180 秒、C/Wasm リンクを省く `--emit mcor`）を設定した。

## 構文解析の速度と記憶量の予算実測

`languages/common/src/cli.rs` の 2 パス並列構文解析と即時 CST 解放、および `languages/scala3/grammar/Scala3.hpeg` の字句および宣言および文規則に対する `%nomemo` 付与後の予算実測は次のとおりである。

| 予算項目 | 計測コマンド | 実測値 | 上限 | 判定 |
| --- | --- | --- | --- | --- |
| Scala 3 100 KB 構文解析時間 | `bin/scala3-parse-ms` | 23,530 ms | <= 45,000 ms | 適合 |
| Scala 3 100 KB 最大 RSS | `bin/scala3-parse-mib` | 1,050 MiB | <= 1,536 MiB | 適合 |

`libpeghs v0.1.0-rc10` 単体の `10 KB` から `20 KB` 解析時と比較すると、`SimpleRef` や `SimpleType` 等の非後戻り末端規則への `%nomemo` 追加により `10 KB` 解析 CPU 時間は `2.409 s` から `1.967 s` へ短縮した。
一方、高負荷ホスト（load average 212 から 322）下でも CPU 時間と MiB 値は安定して再現し、従来の `TupleInstances.scala`（`405,228 B`）で見られた `6.7 GiB` 規模の記憶膨張を抑えて `1,050 MiB` 以内に収まった。

## 既存 10 ライブラリの再分類と実行結果

`/private/tmp/claude-501/s/969936789140/scratchpad/manifest/scala/` の既存 10 ライブラリについて、[ADR 0073](../adr/0073-scala3-parser-budget-and-java-library-replacement.md) の境界基準（本体および推移的依存ソースに `.java` 0 件かつ外部 Java パッケージ依存 0 件）での判定と再実行結果は次のとおりである。

| ライブラリ | 対象ファイル数 | 分類 | 再実行結果と停止箇所 | CPU (s) | 最大 RSS (MiB) |
| --- | --- | --- | --- | --- | --- |
| `typelevel/cats` | 433（main） | 維持（純粋 Scala 3） | `Band.scala` `OK`、`Monad.scala` `unresolved name 'flatMap'` | 1.26 / 1.65 | 118.3 / 121.5 |
| `scalaz/scalaz` | 339（main） | 維持（純粋 Scala 3） | `Equal.scala` `unresolved name 'Equal'` | 1.54 | 101.6 |
| `zio/zio` | 255 + 51（`.java` 1 件除外済み） | 境界外（除外） | `RingBuffer.scala:19:1` `unknown module 'zio.internal.MutableQueueFieldsPadding'` | 3.76 | 103.6 |
| `twitter/util` | 4（`util-hashing` のみ） | 境界外（除外） | `ConsistentHashingDistributor.scala:40:28` `unresolved name 'Math.log10'`、`Distributor.scala:16:23` `unresolved name 'Seq'` | 5.60 | 262.3 |
| `scalanlp/breeze` | 5（`breeze-macros` のみ） | 境界外（除外） | `TypeRelations.scala` `OK`、`expand.scala` `OK`、一括は `AssertImpl.scala:11:70` `unsupported macro construct 'Quoted'` | 3.32 | 245.6 |
| `http4s/http4s` | 0 | 境界外（除外） | 外部 Java 依存（`slf4j`）により対象 0 件 | - | - |
| `slick/slick` | 0 | 境界外（除外） | 外部 Java 依存（`slf4j`、`config`）により対象 0 件 | - | - |
| `scalatra/scalatra` | 0 | 境界外（除外） | 外部 Java 依存（servlet API、`slf4j`）により対象 0 件 | - | - |
| `playframework/playframework` | 0 | 境界外（除外） | 外部 Java 依存（`slf4j`、`jackson`、`guava`）により対象 0 件 | - | - |
| `chipsalliance/chisel` | 0 | 境界外（除外） | 外部 Java 依存（`commons-text`）により対象 0 件 | - | - |

`twitter/util`、`scalanlp/breeze`、および `zio/zio` はいずれも本体が Java ソースまたは Java 外部ライブラリに依存するため、[ADR 0073](../adr/0073-scala3-parser-budget-and-java-library-replacement.md) の規定どおり純粋 Scala 3 母集団から除外した。

## 純粋 Scala 3 10 ライブラリの選定と再実行結果

除外した 8 ライブラリの枠に対し、[同じ言語の依存のソースと一緒にコンパイルする基準での、ライブラリのコンパイル検査](library-compilation-trial-with-same-language-dependencies.md) の候補リポジトリをローカルで監査し、本体 `main` ソースの `.java` 件数 0 件かつ外部 Java Maven 依存 0 件を満たす 8 ライブラリを差し替え先に選定して、維持の 2 件と合わせた 10 ライブラリで単体および先頭 5 ファイル一括の実行を計測した。

| ライブラリ | main Scala ファイル数 | main `.java` | 単体結果（ファイル） | 単体 CPU / RSS | 5 ファイル一括結果と先頭エラー | 5 件 CPU / RSS |
| --- | --- | --- | --- | --- | --- | --- |
| `typelevel/cats` | 675（対象ディレクトリ 288） | 0 | `Semigroup.scala` `unknown module 'compat.scalaVersionSpecific'`（`Band.scala` は `OK`） | 2.04 s / 118.6 MiB | `Align.scala:24:1` `unknown module 'cats.data'` | 7.57 s / 282.3 MiB |
| `scalaz/scalaz` | 401（対象ディレクトリ 291） | 0 | `Semigroup.scala` `unknown module 'Maybe'` | 2.02 s / 135.0 MiB | `Adjunction.scala:12:35` `unresolved name 'leftAdjunct'` | 5.89 s / 212.3 MiB |
| `circe/circe` | 135（core 42） | 0 | `JsonNumber.scala` `unknown module 'cats.kernel'` | 2.02 s / 103.8 MiB | `Derivation.scala:27:5` `unresolved name 'derivation.summonDecoders'` | 4.80 s / 238.6 MiB |
| `optics-dev/Monocle` | 185（core 108） | 0 | `Iso.scala` `unknown module 'cats'` | 4.51 s / 169.9 MiB | `Focus.scala:3:1` `unknown module 'monocle.syntax'` | 6.13 s / 299.7 MiB |
| `typelevel/kittens` | 78（core 36） | 0 | `DerivedBand.scala` `unknown module 'cats.kernel'` | 2.95 s / 111.1 MiB | `Derived.scala:3:1` `unknown module 'shapeless3.deriving'` | 7.26 s / 321.0 MiB |
| `typelevel/cats-parse` | 25（core 13） | 0 | `LocationMap.scala:72:11` `unresolved name 'Caret'` | 2.63 s / 110.2 MiB | `Accumulator.scala:24:1` `unknown module 'cats.data'` | 4.72 s / 265.6 MiB |
| `typelevel/squants` | 103（shared 99） | 0 | `Dimension.scala:71:12` `unresolved name 'QuantityString'` | 1.71 s / 99.2 MiB | `AbstractQuantityNumeric.scala:34:25` `unresolved name 'unit'` | 3.94 s / 271.5 MiB |
| `fthomas/refined` | 94（core 22） | 0 | `generic.scala:9:21` `unresolved name 'refined.generic.Equal'` | 1.32 s / 98.3 MiB | `Inference.scala:14:5` `unresolved name 'copy'` | 3.95 s / 253.8 MiB |
| `scala/scala-parser-combinators` | 29（shared 24） | 0 | `Position.scala` `OK` | 2.34 s / 118.8 MiB | `JavaTokenParsers.scala:32:21` `unresolved name 'Character.isJavaIdentifierStart'` | 9.25 s / 259.0 MiB |
| `com-lihaoyi/pprint` | 19（pprint 8） | 0 | `Util.scala:8:92` `unresolved name 'Iterator.empty'` | 1.92 s / 98.8 MiB | `PPrinter.scala:41:73` `unsupported stdlib or jdk symbol 'Console.out'` | 6.92 s / 320.0 MiB |

あわせて `typelevel/spire`（main Scala 227 ファイル、`.java` 0 件。`benchmark/` の `JavaFib.java` は除外対象外）と `com-lihaoyi/fastparse`（main Scala 57 ファイル、`.java` 0 件）も純粋 Scala 3 候補として確認した。
なお、`typelevel/cats` の `kernel` 5 ファイル一括（`Band.scala`、`BoundedSemilattice.scala`、`CommutativeMonoid.scala`、`CommutativeSemigroup.scala`、`Semilattice.scala`）は `cpu=6.09 s`、最大 RSS `314.0 MiB` で完了し、`BoundedSemilattice.scala:29:22` の `unresolved name 'empty'`（継承元 `Monoid` 未指定）で停止した。
`scala/scala-parser-combinators` の 3 ファイル一括（`Position.scala`、`NoPosition.scala`、`OffsetPosition.scala`）は `cpu=4.40 s`、最大 RSS `147.5 MiB` で完了し、`OffsetPosition.scala:45:19` の `unresolved name 'source.length'` で停止した。

## 残存ギャップと今後の課題

```mermaid
flowchart LR
    A["全 10 純粋 Scala 3 ライブラリ"] --> B["構文解析と基本下ろし通過 (タイムアウト 0 件)"]
    B --> C["未解決依存モジュール解決 (compat / cats.data / shapeless3 等)"]
    B --> D["継承元の修飾なしメンバーと case class copy の解決"]
    B --> E["標準ライブラリ API 拡張 (Seq / Iterator / CharSequence / Console 等)"]
```

今回の再検証により、構文解析ハングやクラスや `given` や標準ライブラリ核の欠如という第一段階の障害は解消し、次の段階の課題が具体的に特定された。

1. **同一ビルド単位の依存マニフェスト統合**: `circe`、`Monocle`、`kittens`、`cats-parse`、`refined` はすべて `cats-core` または `cats-kernel` を別パッケージとして `import` するため、単体や一部ファイルだけでなく `cats` と依存先を束ねたマニフェスト一括入力で評価する必要がある。
2. **継承元メンバーと `case class` の自動生成メソッド**: `cats/Monad.scala` の `flatMap`、`cats/BoundedSemilattice.scala` の `empty`、`refined/Inference.scala` の `copy`、および `squants` の `Dimension` 内自己参照のように、親トレイトの継承メンバーを修飾無しで参照する構文や `case class` 既定の `copy` メソッドの生成を追加する必要がある。
3. **標準ライブラリ核の拡張対象**: 実コードでは `scala.Seq`、`scala.Iterator.empty`、`java.lang.Math.log10`、`java.lang.Character.isJavaIdentifierStart`、`java.lang.CharSequence.length` といった純粋な基底 API の参照頻度が高い。

## 参考文献

- [ADR 0070: Scala 3 のクラス、トレイト、object の継承、トップレベルおよび本体 `val` と `var` と `PatDef`、および本体を持つ `enum` の下ろし](../adr/0070-scala3-classes-traits-and-patdef-lowering.md)
- [ADR 0071: Scala 3 の `given` と `using`、暗黙引数解決、`extension` メソッド、プレースホルダ無名関数、SAM 変換、および型クラス展開](../adr/0071-scala3-given-using-extension-and-typeclass-resolution.md)
- [ADR 0072: Scala 3 の標準ライブラリ核の埋め込みと JDK 境界およびマクロ除外](../adr/0072-scala3-standard-library-and-jdk-boundary.md)
- [ADR 0073: Scala 3 構文解析の速度と記憶量の予算、および Java 依存ライブラリの境界と差し替え](../adr/0073-scala3-parser-budget-and-java-library-replacement.md)
- [Scala 3 予算一覧](../scala3/budgets.md)
- [同じ言語の依存のソースと一緒にコンパイルする基準での、ライブラリのコンパイル検査](library-compilation-trial-with-same-language-dependencies.md)
