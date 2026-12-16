# Scala 3 の構文追加と下ろし修正後のライブラリ再検査

## 概要

[ADR 0060](../adr/0060-grammar-gaps-found-by-the-library-trial.md) と [ADR 0063](../adr/0063-fix-silently-wrong-lowering-of-lambdas-arguments-and-active-patterns.md) の実装に加え、[ADR 0052](../adr/0052-module-qualified-symbols-and-import-resolution.md) と [ADR 0063](../adr/0063-fix-silently-wrong-lowering-of-lambdas-arguments-and-active-patterns.md) の二つの不具合を修正した `mimoid-scala3` で、選んだ Scala 3 のライブラリを再検査した。
検査の結果、[ADR 0060](../adr/0060-grammar-gaps-found-by-the-library-trial.md) が対象とした `algebra/Priority.scala`、`scalaz/Tree.scala`、および `izumi-reflect` の `collections/package.scala` はすべて構文解析を通過した。
一方で、大規模な 3 ライブラリは全ファイルの一括構文解析が 180 秒から 300 秒の制限時間内に終わらず、先頭 15 ファイルの組や単体実行ではいずれも `ClassDef` または `PatDef` の `unsupported declaration` で停止した。

他言語依存のため本体のファイルが 0 件となった 5 ライブラリと、小モジュールのみ残った 2 ライブラリの現状および差し替え候補も確認した。
候補のうち `circe/circe` と `optics-dev/Monocle` は Java ソースを持たないが、`typelevel/cats-effect` は 7 個の `.java` ファイルを本体に含むことが分かった。

## 範囲と方法

検査の対象は、[同じ言語の依存のソースと一緒にコンパイルする基準での、ライブラリのコンパイル検査](library-compilation-trial-with-same-language-dependencies.md)で作った Scala 3 の 10 ライブラリの一覧である。
一覧のうち本体のファイルを持つ 5 ライブラリ（合計 1,087 ファイル）を、修正済みコミット `42f96f8`（`typelevel/cats` 以外の全件実行は同じ修正を含まない直前の `d6c9a7a` で実施し、単体および部分実行は `42f96f8` で実施）でビルドしたリリース版の `mimoid-scala3` に渡した。
実行環境は `aarch64-apple-darwin`（macOS）であり、計測時のマシンの負荷（load average 100 から 193）が高い状態だった。

各ライブラリの全体実行は `--emit obj --no-opt` を指定し、`typelevel/cats` は 180 秒、他は 300 秒の壁時計タイムアウトを設けて `/usr/bin/time -l` で経過時間、CPU 時間、および最大 RSS を記録した。
全体実行がタイムアウトした 3 ライブラリについては、構文解析を通過した箇所の次のエラーを確かめるため、[ADR 0060](../adr/0060-grammar-gaps-found-by-the-library-trial.md) で問題となった単体ファイルと各一覧の先頭 15 ファイルも実行した。

## 既存の修正と検証

再調査に先立ち、既存の採択済み ADR に反する二つの不具合を検出し、回帰テストを先に書いて失敗を確認したうえで `languages/scala3/src/lower.rs` を修正した。

- [ADR 0052](../adr/0052-module-qualified-symbols-and-import-resolution.md) に関して、`resolve_module_ref`（`languages/scala3/src/lower.rs:1102`）が先頭の `_root_` を外す一方、`is_stdlib_path`（同 `63-67` 行）が `_root_` を外さないため、`import _root_.scala.StringContext`（`zio_zio` の `BuildInfo.scala:23`）や `import _root_.java.math.{ BigDecimal, BigInteger }`（`scalaz_scalaz` の `String.scala:4`）が `unknown module` になっていた。
- [ADR 0063](../adr/0063-fix-silently-wrong-lowering-of-lambdas-arguments-and-active-patterns.md) に関して、`lower_simple_expr`（`languages/scala3/src/lower.rs:2051` と `2060` 行）が最初の後続節を `ArgumentExprs` に限っていたため、`f[Int](41)(y => y + 1)` のように明示の型引数 `ExprTypeArgs` を挟む呼び出しが通常の関数呼び出しとして下ろされず、Wasm の検証失敗（`not enough arguments on the stack for call`）を起こしていた。

修正後、`cargo test --manifest-path languages/scala3/Cargo.toml --locked` の全 67 件（`adr0060` 5 件、`adr0063` 6 件、`e2e` 56 件）と `cargo clippy --manifest-path languages/scala3/Cargo.toml --all-targets --locked -- -D warnings` がすべて通った。

## 結果と詳細

### 非空 5 ライブラリの実行結果

全ファイル一括実行と、タイムアウトした 3 ライブラリの部分実行の結果は次の表のとおりである。

| ライブラリ | ファイル数 | 終了コード | wall | user | 最大 RSS | 結果または最初のエラー |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| `twitter/util` | 4 | 1 | 4.12 s | 1.26 s | 197.5 MiB | `ConsistentHashingDistributor.scala:14:7`: ``unsupported declaration `ClassDef` `` |
| `scalanlp/breeze` | 5 | 1 | 1.12 s | 0.53 s | 118.5 MiB | `TypeRelations.scala:7:15`: ``unsupported declaration `PatDef` `` |
| `typelevel/cats` | 433 | 142 | 180.25 s | 32.94 s | 3.87 GiB | 180 秒で時間切れ（`TupleInstances.scala` 構文解析中とみられる） |
| `scalaz/scalaz` | 339 | 142 | 300.04 s | 53.24 s | 962.7 MiB | 300 秒で時間切れ（全ファイルの順次構文解析中） |
| `zio/zio` | 306 | 142 | 300.05 s | 64.41 s | 1.32 GiB | 300 秒で時間切れ（全ファイルの順次構文解析中） |

先頭 15 ファイルおよび [ADR 0060](../adr/0060-grammar-gaps-found-by-the-library-trial.md) 関連の単体ファイルでの確認結果は次のとおりである。

| 対象 | 終了コード | 結果または最初のエラー |
| --- | ---: | --- |
| `algebra/Priority.scala`（`cats` 単体） | 1 | `Priority.scala:37:14`: ``unsupported declaration `ClassDef` `` |
| `scalaz/Tree.scala`（`scalaz` 単体） | 1 | `Tree.scala:3:1`: ``unknown module `scalaz.Free` `` |
| `izumi-reflect/.../collections/package.scala`（`zio` 依存単体） | 0 | 構文解析およびオブジェクト生成を通過 |
| `typelevel/cats` 先頭 15 ファイル | 1 | `Band.scala:30:7`: ``unsupported declaration `ClassDef` `` |
| `scalaz/scalaz` 先頭 15 ファイル | 1 | `APair.scala:21:23`: ``unsupported declaration `ClassDef` `` |
| `zio/zio` 先頭 15 ファイル | 1 | `DebugProperties.scala:39:13`: ``unsupported declaration `PatDef` `` |
| `zio/internal/RingBuffer.scala`（`zio` 単体） | 1 | `RingBuffer.scala:19:1`: ``unknown module `zio.internal.MutableQueueFieldsPadding` `` |

### 構文解析と残る仕様不足の分類

1,087 ファイル全体に対する静的な出現調査とコード確認により、残る障壁は次の四つに分類できる。

第一は、`class`、`trait`、`val`、`var`、オブジェクト継承、無名クラスなどの宣言と OOP 機構の未実装である。
`class` または `trait` は `typelevel/cats` の 350/433 ファイル、`scalaz/scalaz` の 328/339 ファイル、`zio/zio` の 169/306 ファイル、`twitter/util` の 4/4 ファイル、`scalanlp/breeze` の 2/5 ファイルに現れる。
`val` または `var` のメンバー定義もそれぞれ 209、191、216、3、3 ファイルに現れる。

第二は、型検査、`given` と `using`、`implicit`、`extension`、SAM 変換、および型クラス展開の欠如である。
`implicit def`、`implicit val`、または `implicit class` は `cats` の 229、`scalaz` の 289、`zio` の 53 ファイルに現れ、`given` と `extension` も使われている。
また、`cats/kernel/Band.scala:45` の `cmb(_, _)` のようなプレースホルダ無名関数と SAM 変換、`scalaz/Tree.scala:20` のコンテキスト境界 `[B: Monoid]` も未対応である。

第三は、`scala-library`（2.13）と `scala3-library_3`、および JDK 境界の未整備である。
現在の `languages/scala3/src/lower.rs:37-61`（`STDLIB_ROOTS`）は標準パッケージの `import` を読み飛ばすだけで、定義を持たない。
`scala.collection`（`cats` 63、`scalaz` 20、`zio` 56 ファイル）や `scala.util`、`StringContext`（補間文字列）、`Predef`（`implicitly`、`summon`、`=:=`）の定義が存在しない。

第四は、構文解析の速度と記憶量のボトルネック、および Java 依存ライブラリの境界である。
`languages/common/src/cli.rs:343-346` は全入力を単一スレッドで順に構文解析してすべての `CstNode` を同時にメモリへ保持しており、`TupleInstances.scala`（405,228 B）や `ZIO.scala`（297,467 B）を含む大規模ライブラリでは解析段階で記憶量と時間が急増する。
また、`summary.tsv` が示すとおり `http4s`、`slick`、`scalatra`、`play`、`chisel` は本体が Java ライブラリに依存して 0 件となっており、`twitter/util`（4 件のみ残存し、残った `util-hashing` も `java.security.MessageDigest` と `java.util.TreeMap` を参照）と `scalanlp/breeze`（5 件のみ残存し、うち 3 件が `scala.quoted` マクロ）は本体の中核が除外されている。
差し替え候補の表（[同じ言語の依存のソースと一緒にコンパイルする基準での、ライブラリのコンパイル検査](library-compilation-trial-with-same-language-dependencies.md) 442 から 458 行）にある `typelevel/cats-effect` は `core/jvm/src/main/java/` に 7 個の `.java` ファイルを含み、`typelevel/fs2` もこれに依存するため、`circe/circe` と `optics-dev/Monocle` のように `.java` ファイルを持たない候補とは区別が必要である。

## 参考文献

- [6 言語の人気ライブラリを用いたコンパイル検査](six-language-popular-library-compilation-trial.md)
- [同じ言語の依存のソースと一緒にコンパイルする基準での、ライブラリのコンパイル検査](library-compilation-trial-with-same-language-dependencies.md)
- [ADR 0051: 言語のフロントエンドで、下ろせない宣言を黙って捨てずにエラーにする](../adr/0051-report-unsupported-declarations-in-language-frontends.md)
- [ADR 0052: 言語のフロントエンドで、記号をモジュールで修飾し、`import` と `open` を解決する](../adr/0052-module-qualified-symbols-and-import-resolution.md)
- [ADR 0060: ライブラリの検査で見つかった構文の不足を、5 言語の文法に足す](../adr/0060-grammar-gaps-found-by-the-library-trial.md)
- [ADR 0063: Koka の後置の引数、Scala 3 の複数の引数の並び、F# の能動パターンの下ろしの不具合を直す](../adr/0063-fix-silently-wrong-lowering-of-lambdas-arguments-and-active-patterns.md)
- スクラッチの Scala 3 一覧およびログ: `/private/tmp/claude-501/s/969936789140/scratchpad/manifest/scala/{summary.tsv,*.tsv,*.files}`（2026-12-15 参照）
