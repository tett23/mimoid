# ADR 0073: Scala 3 構文解析の速度と記憶量の予算、および Java 依存ライブラリの境界と差し替え

Status: proposed

## 文脈

Scala 3 のライブラリ検証では、言語仕様の不足だけでなく、構文解析の計算資源と評価対象ライブラリの選定境界の二つが全体を止めている。

第一に、構文解析の時間と記憶量が大規模ファイルで急増する。
`languages/common/src/cli.rs:343-346` はすべての入力ファイルを単一スレッドで順に構文解析し、全ファイルの `CstNode` 木を同時にメモリへ保持する。
その結果、1,087 ファイル中の大規模ファイル（`TupleInstances.scala` 405,228 B、`ZIO.scala` 297,467 B、`ZStream.scala` 278,720 B）を含むライブラリは制限時間内に構文解析を終えられない。

第二に、選んだ 10 ライブラリの半数以上が Java ライブラリや本体内の `.java` ファイルに依存している。
[同じ言語の依存のソースと一緒にコンパイルする基準での、ライブラリのコンパイル検査](../research/library-compilation-trial-with-same-language-dependencies.md)（431 から 458 行）は、他言語依存のため 0 件となった 5 ライブラリと小モジュールだけが残った 2 ライブラリを差し替えるかを未決事項として残した。

この ADR は、Scala 3 フロントエンドの構文解析に対する速度と記憶量の改善策と予算（`docs/scala3/budgets.md` 連携）、および Java 依存ライブラリの除外境界と 10 ライブラリの差し替え規則を定める。

## 調査した事項

`languages/common/src/cli.rs`、`languages/common/src/peghs.rs`、スクラッチのマニフェスト（`/private/tmp/claude-501/s/969936789140/scratchpad/manifest/scala/`）、および実測ログを調べた。

### 構文解析の時間と記憶量のボトルネック

`languages/common/src/cli.rs` と `languages/common/src/peghs.rs` の構成、および実測結果は次のとおりである。

- `compile_sources`（`languages/common/src/cli.rs:339-369`）は、`inputs.iter().map(|src| (frontend.parse)(src)).collect::<Result<Vec<_>, String>>()?` で全入力ファイルの `CstNode` を一括生成して保持したまま、続けて `collect_interface` と `compile_source` を走らせる。
- `parse_cst`（`languages/common/src/peghs.rs:187-205`）は、`peghs_parse` が返す CST JSON 全体の文字列を一度ヒープへコピーし（180 行）、`read_cst_json` で各ノードの `kind`、`label`、`text` を個別に `String` 確保して木を組む。
- 既存の計測（[同じ言語の依存のソースと一緒にコンパイルする基準での、ライブラリのコンパイル検査](../research/library-compilation-trial-with-same-language-dependencies.md) 356 から 412 行）では、575 ファイルの解析で user 139.73 秒（バイトあたり約 58 µs）、`sample` 標本の 59.4% が GHC ランタイムの GC（`evacuate1` 等）であり、`TupleInstances.scala`（405,228 B）単独で約 56 秒の CPU 時間と約 6.7 GB の RSS を使った。
- 今回の再実行（高負荷環境下、load average 100 から 193）でも、`typelevel/cats`（433 ファイル、2,985,799 B）は 180 秒制限で時間切れ（`exit=142`、wall 180.25 s、user 32.94 s、最大 RSS 4,150,820,864 B ≒ 3.87 GiB）、`scalaz/scalaz`（339 ファイル、1,608,783 B）は 300 秒制限で時間切れ（wall 300.04 s、user 53.24 s、最大 RSS 1,009,434,624 B ≒ 962.7 MiB）、`zio/zio`（306 ファイル、3,433,338 B）は 300 秒制限で時間切れ（wall 300.05 s、user 64.41 s、最大 RSS 1,418,838,016 B ≒ 1.32 GiB）となった。

### Java 依存ライブラリの現状と差し替え候補

マニフェスト（`summary.tsv` と各 `.tsv`）および候補リポジトリの `.java` ファイル有無を調べた結果は次のとおりである。

- `http4s/http4s`、`slick/slick`、`scalatra/scalatra`、`playframework/playframework`、`chipsalliance/chisel` の 5 ライブラリは、本体モジュールが `slf4j`、servlet API、`commons-text`、Jackson、Typesafe Config などの Java ライブラリに依存するため、コンパイル対象ファイル数が 0 である。
- `twitter/util` は、本体である `util-core`（Java 依存、253 ファイル）が除外されて `util-hashing`（4 ファイル、16,849 B）だけが残り、その 4 ファイルも `ConsistentHashingDistributor.scala:3-4` や `Hashable.scala:4` で `java.security.MessageDigest` と `java.util.TreeMap` を使う。
- `scalanlp/breeze` は、本体である `math` と `viz`（351 ファイル）が Java 数値演算ライブラリ（netlib、commons-math3 等）に依存して除外され、`breeze-macros`（5 ファイル、7,647 B）だけが残った。残る 5 ファイルのうち 3 ファイルは `scala.quoted` マクロである。
- `zio/zio`（306 ファイル）は、`zio` コアの `core/jvm/src/main/java/zio/internal/MutableQueueFieldsPadding.java`（5,536 B）を除外して 255 の本体ファイルと 51 の依存ファイルを残したが、そのため `RingBuffer.scala:19:1` が `unknown module 'zio.internal.MutableQueueFieldsPadding'` で停止する。
- [同じ言語の依存のソースと一緒にコンパイルする基準での、ライブラリのコンパイル検査](../research/library-compilation-trial-with-same-language-dependencies.md)（442 から 458 行）の候補をローカルで確認したところ、`typelevel/cats-effect` は `core/jvm/src/main/java/` に 7 個の `.java` ファイル（`IOFiberConstants.java`、`LocalQueue.java`、`Signal.java` 等）を含み、`typelevel/fs2` も `fs2-core` でその `cats-effect` に依存する。一方、`circe/circe`（`build.sbt:261-278`、`.java` ファイル 0 個）と `optics-dev/Monocle`（`build.sbt:168-174`、`.java` ファイル 0 個）は `.java` ソースを持たない。

## 実装すること

### 構文解析のメモリ保持削減と並列化

`languages/common/src/cli.rs` と `libpeghs` 連携を二段階の設計へ改め、全入力の CST を同時に抱えないようにする。

- `compile_sources`（`languages/common/src/cli.rs:339-369`）において、第 1 パスは各入力ファイルを並列に構文解析して `ModuleInterface` だけを取り出し、直後に `CstNode` を（[ADR 0059](0059-deep-syntax-trees-and-non-utf8-sources-in-language-frontends.md) の非再帰解放で）破棄する。あるいは `libpeghs` 側から文字列コピー無しにコンパクトなノード列（文字列インターン済みタグ ID とバイト範囲オフセットのみを保持し、`text` 文字列は元ソースのスライスから引く表現）を受け取る形へ移行する。
- 第 2 パスは `NameEnv` 完成後に各ファイルを独立して再構文解析（または第 1 パスの軽量バイト列キャッシュから復元）して下ろしを行い、`FrontendCoreModule` だけを残して CST を解放する。これにより同時に生存する CST の記憶上限をファイル合計ではなく最大 1 ファイル（または並列スレッド数分）に抑える。
- さらに `Scala3.hpeg` と `libpeghs` 側のパックラットメモ化について、反復規則（`TemplateStats` や `TopStats` など行単位で独立する文の並び）で完了済み位置より前のメモ表を解放する、または `TupleInstances.scala` 相当の反復大規模入力に対するメモ消費が入力バイト数に対し線形（定数倍が実測で検証された範囲内）に収まるよう `libpeghs` 側の改善を行う。

### 構文解析の速度と記憶量の予算（`docs/scala3/budgets.md` 連携）

`conformance-audit` スキルの手順に従い、Scala 3 パーサのベンチマーク予算を新設して `docs/scala3/budgets.md` へ登録する準備を行う。

- 計測専用の決定論的ベンチマーク入力（たとえば 100 KB 級の純粋 Scala 3 反復定義ファイルを生成するスクリプトまたはテスト入力、および `languages/scala3/tests/` 内の `TupleInstances` 相当の反復ベンチマーク）を用意し、バイナリ単体で構文解析時間（ミリ秒）と最大 RSS（MiB）を標準出力の最終行へ単一数値で出す計測コマンド（`bin/scala3-parse-ms` 等）を置く。
- 目標上限の初期案は、100 KB の反復 Scala 3 ソースに対する単独構文解析で、経過時間 5,000 ms 以下、最大 RSS 512 MiB 以下とする（最終的な閾値は改善実装後の実測中央値に基づいて採択時に確定し、同時に `docs/scala3/budgets.md` を更新する）。

### Java 依存ライブラリの境界判定と 10 ライブラリの差し替え規則

ライブラリの評価母集団を正確にするため、Java 依存ライブラリの除外と差し替えの規則を固定する。

- **純粋 Scala 3 評価対象の基準**: 本体の主要公開モジュールおよびその推移的 Scala 依存のすべてが、1. 本体および依存ソース内に `.java` ファイルを含まないこと、2. 外部 Java パッケージ（`java.*` / `javax.*` 以外の Maven Java アーティファクト）に依存しないこと、の 2 条件を満たすものだけを「純粋 Scala 3 評価対象」とする。
- **既存 10 ライブラリの再分類と差し替え**:
  - 維持: `typelevel/cats`、`scalaz/scalaz`（本体は純粋 Scala 3 で完結する）。
  - 境界外として除外と差し替え: `http4s/http4s`、`slick/slick`、`scalatra/scalatra`、`playframework/playframework`、`chipsalliance/chisel`（本体が 0 件）、`twitter/util`（本体 `util-core` が除外され `util-hashing` のみ残存かつ JDK 暗号依存）、`scalanlp/breeze`（本体 `math` が除外され `breeze-macros` のみ残存かつ `scala.quoted` マクロ専用）、および `zio/zio`（本体コアが `MutableQueueFieldsPadding.java` と `java.util.concurrent` に直接依存）。
  - 差し替え先の選定手順: [同じ言語の依存のソースと一緒にコンパイルする基準での、ライブラリのコンパイル検査](../research/library-compilation-trial-with-same-language-dependencies.md) 442 から 458 行の候補から、`circe/circe`、`optics-dev/Monocle` を優先採用し、残りの枠は `typelevel/spire`、`fthomas/refined`、および `zio/zio-json` 等のうち上記 2 条件（`.java` ファイル 0 個かつ外部 Java 依存なし）を依存木まで確認して満たすライブラリで埋める。`typelevel/cats-effect` と `typelevel/fs2` は本体および推移的依存に `.java` ファイルを含むため、別の扱い（「最小 Java ランタイム境界あり」枠または除外）とする。

## 実装しないこと

- Java ソースファイル（`.java`）の構文解析および JVM バイトコードの読み込み。
- `libpeghs` 以外の外部公式 Scala 3 コンパイラ（`scalac`）や JVM への依存（[ADR 0023](0023-peghs-libpeghs-language-frontends.md) の方針を維持する）。
- この `Status: proposed` の段階での `docs/scala3/budgets.md` の直接作成（予算の数値確定と実装のコミットと同時に作成する）。

## 型とデータ構造

`languages/common/src/cli.rs` の `compile_sources` で全 `CstNode` を同時に保持しないための 2 パス処理インタフェース案を示す。

```rust
/// 2 パス構文解析で同時に生存する CST を 1 ファイル（または並列数）分に抑えるドライバ（案）
pub fn compile_sources_streaming(
    frontend: &ModuleFrontend,
    inputs: &[SourceText],
) -> Result<Vec<FrontendCoreModule>, String> {
    // Pass 1: 並列に parse -> collect_interface を実行し、CstNode を即座に drop する
    // Pass 2: NameEnv 構築後に各入力を parse -> compile_source し、CstNode を即座に drop する
    // （または軽量ノード列キャッシュを使う場合は 1 回のみの parse で済ませる）
}
```

## 不変条件

- `I1`: 複数の入力ファイルを渡したとき、`compile_sources` が返す `FrontendCoreModule` の列とエラー位置は、1 パス全保持方式と 2 パス解放方式で一致する。
- `I2`: 100 KB 級の反復 Scala 3 ソースの構文解析において、経過時間と最大 RSS が `docs/scala3/budgets.md` に定める上限を超えない。
- `I3`: 純粋 Scala 3 評価対象として選んだライブラリの一覧には、`.java` ファイルも外部 Java パッケージ依存も（テストとベンチマークを除き）1 件も含まれない。
- `I4`: 既存の `languages/scala3` および `languages/common` のテストがすべて通る。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 複数ファイルの Scala 3 プログラム（正常系とエラー系） | 従来の出力および最初のエラー位置と完全一致 | `I1` |
| 100 KB 級の生成反復 Scala 3 ソース（`TupleInstances` 型の規則列） | 時間と最大 RSS ともに予算値以下 | `I2` |
| `circe/circe` と `optics-dev/Monocle` の本体および依存ファイル一覧 | `.java` ファイル数 0、外部 Java 依存数 0 | `I3` |
| `typelevel/cats-effect`（7 個の `.java` を含む） | 純粋 Scala 3 評価対象から分離される | `I3` |
| 既存の E2E テストと単体テスト | すべて通過 | `I4` |

## 受けいれ条件

- `A1`: 境界の表の各行のテストが通る。
- `A2`: `docs/scala3/budgets.md` に Scala 3 構文解析の時間予算と記憶予算の行を追加し、`bin/budget-check` 形式で計測コマンドが動作する。
- `A3`: 差し替え後の Scala 3 の 10 ライブラリ一覧と各 `.tsv` を作成し、再計測した所要時間、最大 RSS、およびエラー分類を `docs/research/` に記録する。

## テスト設計

`languages/common/tests/` と `languages/scala3/tests/` に、`I1`（1 パス保持とストリーミング解放の同値性比較）と `I2`（合成 100 KB 入力での構文解析完了とサイズ検証）のテストを `adr0073_i1_...` の形式で先に書き、失敗または未達を確認してから実装する。
`A2` の予算計測は `scripts/` または `bin/` の計測スクリプトで中央値を測って確認し、`A3` はリリースバイナリを手で実行して確認する。

## トレードオフ

全 CST を捨てて第 2 パスで再構文解析する選択は、メモリピークを劇的に下げられる反面、もし再構文解析を 2 回行うと総 CPU 時間が最大 2 倍になる。
そのため、第 1 パスで `ModuleInterface` を抽出するだけでなく、ファイル単位で並列構文解析すること、あるいは `libpeghs` 側で CST ノードの JSON 展開を廃して軽量バイナリ木（ソーススライス参照）へ替える改善と組み合わせることで、CPU 時間と RSS の両方を抑える。

`zio/zio` や `typelevel/cats-effect` のように本体に少数（1 から 7 個）の `.java` ファイルを含むライブラリを純粋 Scala 3 対象から外す選択は、スター数の多い人気ライブラリが対象から減るという欠点がある。
しかし、Java ソースのコンパイルや `java.util.concurrent` の再実装は Scala 3 フロントエンドの範囲を超え、いつまでも `unknown module`（`MutableQueueFieldsPadding` 等）で停止する原因になるため、境界を厳格に保つ方が進捗と評価の再現性に優れる。

## 参考文献

- [ADR 0001: docs/ のみ変更時の Rust 検査省略と CI 時間予算 300 秒の導入](0001-ci-docs-only-and-time-budget.md)
- [ADR 0023: `libpeghs` による非 Emet 6 言語の独立フロントエンドと配布バイナリの導入](0023-peghs-libpeghs-language-frontends.md)
- [ADR 0059: 言語のフロントエンドで、深い構文木と UTF-8 でないソースを受け付ける](0059-deep-syntax-trees-and-non-utf8-sources-in-language-frontends.md)
- [同じ言語の依存のソースと一緒にコンパイルする基準での、ライブラリのコンパイル検査](../research/library-compilation-trial-with-same-language-dependencies.md) 352 から 470 行
- [Scala 3 の構文追加と下ろし修正後のライブラリ再検査](../research/scala3-library-trial-recheck.md)
- 調べた版: tett23/mimoid `42f96f8` の `languages/common/src/cli.rs`、`languages/common/src/peghs.rs`、`docs/budgets.md`、および `/private/tmp/claude-501/s/969936789140/scratchpad/manifest/scala/*.tsv`
