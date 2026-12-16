# ADR 0072: Scala 3 の標準ライブラリ（`scala-library` と `scala3-library_3`）の最小核の下ろしと JDK 境界の定義

Status: proposed

## 文脈

Scala 3 のライブラリ検証では、`scala-library`（2.13）と `scala3-library_3`、および JDK 17 以上を標準ライブラリの境界として入力一覧から除外している（[同じ言語の依存のソースと一緒にコンパイルする基準での、ライブラリのコンパイル検査](../research/library-compilation-trial-with-same-language-dependencies.md) 76 から 86 行）。
しかし、現在の Scala 3 フロントエンド（`languages/scala3/src/lower.rs:37-67`）は、`STDLIB_ROOTS` に該当するモジュールの `import` を読み飛ばすだけであり、標準ライブラリの型と関数をほとんど持たない。

Koka は [ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md) で、OCaml は [ADR 0064](0064-ocaml-standard-library-from-source-and-local-opens.md) で、標準ライブラリをソースから埋め込みつつ低水準演算を mimoid の組み込み演算へ置き換える構成を採った。
一方、Scala の標準ライブラリ全体は JVM と JDK のクラス群（`java.lang.*`、`java.util.concurrent.*`、`sun.misc.Unsafe` 等）と深く結びついており、丸ごと埋め込むことはできない。
さらに、`java.*` や `scala.quoted` マクロを参照するコードが未対応のまま残ると、純粋 Scala 部分の不足と JVM 依存の境界が区別できない。

この ADR は、Scala 3 フロントエンドにおいて、`scala-library`（2.13）と `scala3-library_3` のうち純粋 Scala の核を埋め込みソースと組み込み演算で提供し、JDK とコンパイル時マクロの境界を明示する。

## 調査した事項

`languages/scala3/src/lower.rs`（コミット `42f96f8`）と、Scala 3 の 5 ライブラリの 1,087 ファイルを調べた。

### 現在の組み込み照合の範囲

`languages/scala3/src/lower.rs` が提供する標準ライブラリの機能は、次の箇所に限られている。

- `STDLIB_ROOTS`（37 から 61 行）は `scala`、`java`、`javax`、`jdk`、`sun`、`Predef`、`Console`、および `scala.*` の主要サブパッケージの `import` をスキップする。
- `lower_builtin_call`（2463 から 2525 行）は、`println`、`scala.math.abs`、`scala.math.round`、および `Some` の 4 種だけを名前照合する。
- `lower_method_call`（2527 から 2546 行）は `charAt` と配列の `apply` のみを処理し、`lower_property`（2548 から 2623 行）は `.length`、`.toInt`、`.toDouble`、`.toString`、および `._1` から `._4` のみを処理する。
- `lower_literal`（3197 から 3251 行）は `InterpolatedString`（`s"..."`、`f"..."`、`raw"..."`、`Scala3.hpeg` 203 行）を扱わず、既定値の `int(0)` を返す（3250 行）。

### 5 ライブラリにおける `scala.*`、`java.*`、およびマクロの参照

5 ライブラリのソースに対する `import` と構成要素の出現集計は次のとおりである。

- `scala.*` の参照は、`scala.collection`（`cats` 63、`scalaz` 20、`zio` 56、`breeze` 1 ファイル）、`scala.annotation`（`cats` 58、`scalaz` 26、`zio` 42、`breeze` 1 ファイル）、`scala.util`（`cats` 31、`scalaz` 7、`zio` 25、`util` 1 ファイル）、`scala.concurrent`（`cats` 14、`scalaz` 4、`zio` 15 ファイル）、`scala.math`（`scalaz` 3 ファイル）に集中する。
- 共通基底トレイト（`Any`、`AnyVal`、`Product`、`Serializable`）、`Predef` の関数と型（`identity`、`implicitly`、`summon`、`require`、`assert`、`=:=`、`<:<`）、基本データ型（`Option`、`Either`、`Try`、`List`、`Vector`、`Seq`、`Map`、`Set`、`Range`）、`StringContext`（`zio_3-2.1.28/sbt-buildinfo/BuildInfo.scala:23`）、および `scala.util.NotGiven`（`zio/=!=.scala:22`）が多用される。
- `java.*` の参照は、`cats`（`java.util.UUID` 5、`java.lang.Double` 2、`java.lang.Math` 2 ファイル）と `scalaz`（`java.util.concurrent` 3、`java.math` 4、`java.lang.StringBuilder` 1 ファイル）では限定的だが、`zio`（`java.util.concurrent` 80、`java.nio` 18 件以上、`java.io` 14 件以上、`java.lang.management` 7 ファイル）と `twitter/util`（`ConsistentHashingDistributor.scala:3-4` の `java.security.MessageDigest` と `java.util.TreeMap` 等）では本体が JDK に依存する。
- `scala.quoted`（`Quotes`、`Expr`、`'{ ... }`、`${ ... }`）または `scala.compiletime` を使うファイルが、`zio` の 64 ファイル（うち `import scala.quoted` は 18 ファイル）と `scalanlp/breeze` の 3 ファイル（`AssertImpl.scala`、`LoopMacros.scala`、`package.scala`）にある。

## 実装すること

### 純粋 Scala 標準核の埋め込みと組み込みプリミティブ（`languages/scala3/lib/`）

`languages/scala3/lib/` に最小限の純粋 Scala 標準ライブラリ核（Apache License 2.0 の表記を添えた独立実装または抜粋と `NOTICE`）を配置してコンパイラバイナリへ埋め込み、[ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md) と同じくプログラムへ組み込む。

- すべての Scala 3 ソースに対し、`java.lang.*`、`scala.*`、および `scala.Predef.*` が暗黙にインポートされる Scala の規則に従い、埋め込んだ `scala` と `scala.Predef` の公開定義を名前解決の下位に置く（入力ソースが同じモジュール名を定義した場合は入力を優先し、現在の `STDLIB_ROOTS` は埋め込みに無いパッケージに対してのみ一時スキップを維持する）。
- 埋め込み対象に含める最小核は、1. マーカーおよび基底型（`Any`、`AnyVal`、`Product`、`Serializable`、`Throwable`、`RuntimeException`、`IllegalArgumentException`、`NoSuchElementException`、`scala.annotation.*`）、2. `Predef`（`identity`、`const`、`???`、`assert`、`require`、`assume`、`implicitly`、`summon`、`=:=`、`<:<`、`StringContext` の `s` と `raw` 展開）、3. 直和と基本コレクション（`Option`、`Some`、`None`、`Either`、`Left`、`Right`、`Try`、`Success`、`Failure`、`List`、`Nil`、`::`、`Seq`、`Vector`、`IndexedSeq`、`Range`、`Map`、`Set`、`Ordering`、`Numeric`、`scala.math`）、とする。
- `println`、`scala.math.{abs, round, min, max, sqrt, pow, log, ceil}`、文字列演算（`length`、`charAt`、`substring`、`reverse`、`StringBuilder` 互換）、配列演算、および正確な整数変換やビット演算は、組み込み関数識別子（`__mimoid_scala_*` 形式の予約記号）経由で mimoid の `PrimOp` およびホスト効果（[ADR 0018](0018-host-effects-metering-and-embed-abi.md)）へ接続する。
- `InterpolatedString`（`s"..."`、`raw"..."`）を、`StringContext` による連結式（`PrimOp::Append` と `.toString` の組み合わせ）として下ろし、`int(0)` を返す既存の不具合を解消する。

### JDK 境界と未実装標準ライブラリの明示的診断

`java.*`、`javax.*`、`jdk.*`、`sun.*`、および埋め込み核に存在しない `scala.*` のシンボルを、曖昧な `unresolved name` ではなく境界エラーとして識別できるようにする。

- `java.lang.Math`、`java.lang.StringBuilder`、およびプリミティブラッパの純粋変換（`java.lang.{Integer, Long, Double}` の定数とパースなど最小集合）を除き、JDK クラスやメソッド（`java.util.concurrent.*`、`java.nio.*`、`java.io.*`、`java.security.*` 等）を参照または `new` で構築する式は、`` <ファイル>:<行>:<列>: unsupported stdlib or jdk symbol `<名前>` `` のエラーを返す。
- これにより、ライブラリの検証で「純粋 Scala 機能の不足」と「JDK 依存による境界超過」を自動的に分類できるようにする。

### Scala 3 マクロ（`scala.quoted` / `inline`）の境界

コンパイル時マクロと `inline` 修飾の扱いを次のように分ける。

- `Quotes`、`Expr[...]`、引用 `'{ ... }`（`Quoted`、`Scala3.hpeg` 563 行）、接合 `${ ... }`（`ExprSplice`、`Scala3.hpeg` 566 行）、および `scala.compiletime` を含む定義は、通常の下ろし対象に含めず、呼ばれた位置または定義位置で `` <ファイル>:<行>:<列>: unsupported macro construct `<規則または名前>` `` を返す（`inline` 修飾自体は通常の関数や値として下ろすか、マクロ本体を持つ `inline def` だけを境界エラーにする）。

## 実装しないこと

- `scala-library`（2.13）と `scala3-library_3` の JAR 全量および Java クラスライブラリの再現（スレッドプール、ファイル I/O、暗号、JNI 連携）。
- Scala 3 の `scala.quoted` マクロ展開エンジンと Tasty AST リーダ。
- `java.util.concurrent` や `scala.concurrent.Future` などの非同期ランタイム。非同期や並行処理が要る場合は別 ADR で定義する。

## 型とデータ構造

`languages/scala3/src/lower.rs` の組み込み境界に、組み込み標準ライブラリのモジュール一覧と最小 JDK 許可表を定義する。

```rust
/// 埋め込み Scala 3 標準ライブラリソースの登録エントリ
pub struct EmbeddedStdModule {
    pub module_path: &'static [&'static str],
    pub source: &'static str,
}

/// 組み込み演算表と JDK 境界判定結果
pub enum StdBoundaryKind {
    PureEmbedded,           // languages/scala3/lib/ から下ろす
    Intrinsic(PrimOpKind),  // mimoid PrimOp またはランタイムへ直接降下
    UnsupportedJdkOrMacro,  // unsupported stdlib or jdk symbol / macro construct
}
```

## 不変条件

- `I1`: 暗黙の `Predef`、および `scala.Option`、`scala.Either`、`scala.collection.immutable.List`、`scala.util.Try`、`scala.math` などの核定義は、入力に再定義が無くても名前解決でき、下ろしたプログラムが実行できる。
- `I2`: 入力に同じ完全修飾名のモジュールが含まれる場合は、埋め込み標準ライブラリより入力の定義を優先する。
- `I3`: `s"a=${x}"` などの補間文字列リテラルは、式の文字列表現を連結した文字列を返す。
- `I4`: 埋め込みに無い `java.*` / `javax.*` / `jdk.*` / `sun.*` の型や関数を参照する式は、`unsupported stdlib or jdk symbol` のエラーになる。
- `I5`: `'{ ... }` または `${ ... }`（`scala.quoted` マクロ）を含む定義または呼び出しは、`unsupported macro construct` のエラーになる。
- `I6`: 既存の E2E テストと [ADR 0070](0070-scala3-classes-traits-and-patdef-lowering.md)、[ADR 0071](0071-scala3-given-using-extension-and-typeclass-resolution.md) のテストは、プログラムを変えずに同じ出力を出す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `val xs = List(1, 2, 3).map(_ + 10); println(xs.headOption.getOrElse(0))` | `11` | `I1` |
| `val e: Either[String, Int] = Right(40); println(e.map(_ + 2).getOrElse(0))` | `42` | `I1` |
| `val x = 42; println(s"v=$x")` | `v=42` | `I3` |
| 入力ファイルに `package scala; object math { def abs(x: Int) = 99 }` を置き `scala.math.abs(1)` | `99` | `I2` |
| `import java.security.MessageDigest; MessageDigest.getInstance("MD5")` | `unsupported stdlib or jdk symbol` | `I4` |
| `import scala.quoted.*; def m(using Quotes): Expr[Int] = '{ 42 }` | `unsupported macro construct` | `I5` |
| 既存の `SCALA_OFFICIAL` 等の E2E テスト | 従来と同じ出力 | `I6` |

## 受けいれ条件

- `A1`: 境界の表の各行のテストがネイティブと Wasm の両方で通る。
- `A2`: 既存の `languages/scala3` のテストがすべて通る。[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) のテストで未対応の `scala.math.max` を `unresolved name` として確認していた箇所（`languages/scala3/tests/e2e.rs:811-817`）は、埋め込みで解決するものは解決を確かめ、未実装の JDK 境界を確かめるテストを別に置く。
- `A3`: Scala 3 ライブラリの再検査を実施し、標準ライブラリ未定義によるエラー数と `unsupported stdlib or jdk symbol` および `unsupported macro construct` の分類件数を `docs/research/` に記録する。

## テスト設計

`languages/scala3/tests/` に `adr0072.rs` を作成し、境界の表の各行に対応するテストを `adr0072_i1_...` の形式で先に記述して失敗を確かめてから実装する。
`I1` から `I3` はネイティブおよび Wasm で出力を検証し、`I4` と `I5` はエラー種別と行と列の位置を検証する。
`A3` はリリースビルドした `mimoid-scala3` を手で実行して確認する。

## トレードオフ

`scala-library`（2.13）のソースを丸ごと埋め込まない選択は、Scala 標準コレクション全体（`scala.collection.immutable.HashMap` や `LazyList` 等）の完全な再現を後回しにし、必要になったコレクションやメソッドを核から段階的に足す形になる。
一方で、JVM 固有の実装（`Serializable` の `writeReplace`、配列リフレクション `ClassTag`、`sun.misc.Unsafe` 等）を取り込まずに済み、Koka（[ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md)）や OCaml（[ADR 0064](0064-ocaml-standard-library-from-source-and-local-opens.md)）と同様に mimoid の純粋なランタイムと `PrimOp` へ素直に接続できる。

JDK 呼び出しとマクロを独立したエラー種別にする設計は、ライブラリ検査の停止理由を「フロントエンドの言語仕様不足」と「JVM 境界外」へ機械的に切り分けられる利点がある。

## 参考文献

- [ADR 0018: ホスト効果、実行燃料とメモリの計量、および組み込み用 C ABI の導入](0018-host-effects-metering-and-embed-abi.md)
- [ADR 0052: 言語のフロントエンドで、記号をモジュールで修飾し、`import` と `open` を解決する](0052-module-qualified-symbols-and-import-resolution.md)
- [ADR 0058: Koka の標準のライブラリを Koka のソースから下ろし、`extern` を mimoid の組み込みの演算に置き換え、最上位の `val` を下ろす](0058-koka-standard-library-from-source-and-top-level-values.md)
- [ADR 0064: OCaml の標準のライブラリを OCaml のソースから下ろし、`external` を mimoid の組み込みの演算に置き換え、局所の `open` を下ろす](0064-ocaml-standard-library-from-source-and-local-opens.md)
- [同じ言語の依存のソースと一緒にコンパイルする基準での、ライブラリのコンパイル検査](../research/library-compilation-trial-with-same-language-dependencies.md) 74 から 86 行
- 調べた版: tett23/mimoid `42f96f8` の `languages/scala3/src/lower.rs`、`languages/scala3/tests/e2e.rs`、および `/private/tmp/claude-501/s/969936789140/scratchpad/` の各ソース（`BuildInfo.scala:23`、`=!=.scala:22`、`ConsistentHashingDistributor.scala:3-4`、`LoopMacros.scala:8-17`）
