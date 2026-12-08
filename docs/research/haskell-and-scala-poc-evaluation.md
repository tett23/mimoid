# Haskell と Scala の PoC 実装による接続方式の実測評価

本文書は、[Haskell と Scala のコンパイル実現要件と公式コンパイラ調査](haskell-and-scala-compilation-survey.md)で候補に挙げた接続方式を PoC として実装し、実測に基づいて `mimoid` への最適な接続点を評価した結果である。

## 評価の対象と共通ベンチマーク

比較の条件を揃えるため、Haskell 側と Scala 側の双方に同一アルゴリズムの共通ベンチマーク（`Bench.hs` および `Bench.scala`）を用意し、GHC 9.14.1 と Scala 3.5.1 のツールチェーンで実機実行した。
ベンチマークには末尾再帰の累積和 `sumAcc(100000, 0)`、100,000 段の非末尾再帰 `sumNonTail(100000)`、相互再帰 `isEven(100000)` / `isOdd`、および代数的データ型 `Tree`（`Leaf` と `Node`）を構築して走査する非末尾再帰 `sumTree(mkTree(10))` を含めた。
期待される出力は `benchMain` が `5000051025`、`sumNonTail(100000)` と `sumAcc(100000, 0)` が `5000050000`、`isEven(100000)` が `1` である。

実験環境は Apple Silicon（`aarch64-apple-darwin`）、GHC 9.14.1、Scala 3.5.1、Node.js v26.13.1（WebAssembly 実行）、および Apple `clang`（生成した `aarch64-apple-darwin` オブジェクトファイルへのリンク実行）である。
また、実用言語機能との差分を測るため、型クラスと無限循環リスト `ones = 1 : ones` を含む `Probe.hs`、ならびに可変フィールド `var`、クロージャ、`try` / `catch` を含む `Probe.scala` を追加でコンパイルして出力を観察した。

## 実装した 4 つの PoC

Haskell 向けに 2 方式、Scala 向けに 2 方式の合計 4 つの PoC を構築した。

1. **H1（GHC `LatePlugin` Core JSON から `mimoid::ast::Module` 経由で `mCore` へ接続）**: GHC の `LatePlugin` フックで `CgGuts` からデータ型と `CoreBind` を JSON へ出力し、Rust の変換器で [ast.rs](../../src/ast.rs) の `Module` へ写像して `mimoid::compile_modules` を呼び出す。`I#` のボックス化とアンボックスは均一表現へ消去する。
2. **H2（GHC `-ddump-stg-final` から `mssa::SsaProgram` へ直接接続）**: GHC が Unarise 後に生成する STG をパースし、`mCore` を経由せずに直接 [mssa.rs](../../src/mssa.rs) の `SsaProgram` を組み立てて `lower_trampolines`、Wasm 生成、およびネイティブ生成を呼び出す。STG 上の更新可能サンク（`\u []`）は `MakeClosure` と実行時強制ヘルパー `__stg_force_tree` で表現した。
3. **S1（`.tasty` バイナリの純粋 Rust デコーダ）**: `scalac` が出力する `.tasty`（TASTy 28.5.0）のマジックヘッダ、ベース 128 の `Nat`、名前テーブル、`ASTs` セクションのタグ列を外部 JVM なしで直接デコードし、どこまでをそのまま `mimoid` へ落とせるかを検証した。
4. **S2（`scalac` `StandardPlugin` の `MoveStatics` 後から `mimoid::ast::Module` へ接続）**: `scalac` の `PluginPhase` を `MoveStatics` 後（`GenBCode` 前）に挿入し、`TypeDef` と `DefDef` を JSON へ出力して `mimoid::compile_modules` へ渡す。`TailRec` フェーズが生成した `WhileDo` と `Labeled` のループおよび `PatternMatcher` が生成した `isInstanceOf` と `unapply` の列は、変換器側でそれぞれ末尾再帰呼び出しと `Expr::Case` へ復元した。

## 実測結果の比較

4 つの PoC におけるフロントエンド所要時間、中間表現サイズ、`mimoid` 変換とコード生成時間、生成物サイズ、および実行結果を次の表に示す。

| 指標 | H1 (GHC Core Plugin) | H2 (GHC STG 直接 SSA) | S1 (`.tasty` 直接読取) | S2 (`scalac` Plugin) |
| --- | --- | --- | --- | --- |
| 接続先 IR | `ast::Module` (`mCore`) | `SsaProgram` (`mSSA`) | `ast::Module`（部分のみ） | `ast::Module` (`mCore`) |
| 公式フロントエンド実行時間 | `2.324 s` (基底 `0.613 s`) | `0.580 s` (`-ddump-stg-final`) | `6.790 s` (`scalac`) | `6.655 s` (追加負荷ほぼ 0) |
| 中間表現テキスト / バイナリ | Core JSON `8,985 B` | STG `5,450 B` | 4 `.tasty` 計 `6,266 B` | Lowered JSON `5,757 B` |
| Rust 変換時間 | `0.63 ms` | `0.38 ms` | `0.06–1.28 ms` (読取のみ) | `0.33 ms` |
| Wasm 生成時間 / サイズ | `2.40 ms` / `7,498 B` | `0.17 ms` / `2,916 B` | 部分式のみ `1,543 B` | `1.05 ms` / `7,110 B` |
| ARM64 `.o` 生成時間 / サイズ | `2.29 ms` / `13,405 B` | `0.13 ms` / `5,743 B` | 全体変換不可 | `1.13 ms` / `12,356 B` |
| [ADR 0004](../adr/0004-auto-trampoline-fallback.md) CPS / トランポリン | `3` 関数 / `9` 箇所 | `0` (`mCore` を迂回) | 部分のみ | `3` 関数 / `9` 箇所 |
| Wasm `benchMain` (`node`) | `5000051025` (成功) | `5000051025` (成功) | 全体未実行 | `5000051025` (成功) |
| Wasm `sumNonTail(100000)` (`node`) | `5000050000` (成功) | `RangeError` (スタック溢れ) | 全体未実行 | `5000050000` (成功) |
| ARM64 実行 (`clang` リンク) | 全関数一致 (`5000051025` 他) | `sumNonTail(100)=5050` まで確認 | 全体未実行 | 全関数一致 (`5000051025` 他) |

### Haskell PoC（H1 対 H2）から得られた知見

H1 は `mCore` を通るため、[ADR 0004](../adr/0004-auto-trampoline-fallback.md) で導入した非末尾再帰の自動 CPS 変換（`cps_functions_converted: 3`）とトランポリン変換（`trampolines_lowered: 9`）がそのまま機能し、100,000 段の非末尾再帰 `sumNonTail(100000)` が Wasm と `aarch64-apple-darwin` の双方で `5000050000` を返した。
一方、H2 は STG から `mSSA` へ直接変換してコードサイズを抑えられる（Wasm `2,916 B`、ARM64 `5,743 B`）ものの、`mCore` 上の自動 CPS、再利用解析、借用推論をすべて迂回するため、`sumNonTail(100000)` の Wasm 実行が `RangeError: Maximum call stack size exceeded` で失敗した。

したがって、STG を直接 `mSSA` へ入れる設計（H2）は `mimoid` の強みである純粋関数最適化とスタック安全性を失う欠点が大きい。
さらに、GHC 9.14.1 で H1 のプラグインを動的ロードすると実行時間が `0.613 s` から `2.324 s` へ増える一方、`Core` 自体の構造は単純で型クラスの辞書渡し（`Probe.hs` の `$fValInt` 等）も GHC `-O` が大部分を特殊化消去するため、長期的には Core JSON 出力またはシリアライズされた Core の読取が最も堅実である。
ただし、`Probe.hs` の無限循環リスト `ones = 1 : ones` のような再帰 CAF は正格評価（[mcore.rs](../../src/mcore.rs) の `StrictCycleError`）と衝突するため、静的サンクまたはブラックホール化の実体化が別途必要になる。

### Scala PoC（S1 対 S2）から得られた知見

S1 の純粋 Rust `.tasty` デコーダは `0.06–1.28 ms` と高速に動作し、TASTy 28.5.0 の構造を解読できることを実証したが、実プログラム全体のバックエンド入力としては 4 つの障壁が観測された。
第一に、`Bench.scala` 1 ファイルでも `Tree.tasty`（`398 B`）、`Leaf.tasty`（`1,987 B`）、`Node.tasty`（`2,029 B`）、`Bench.tasty`（`1,852 B`）の 4 ファイルへ分割出力され、単体ファイルだけではコンストラクタの定義が完結しない。
第二に、`case class` の `.tasty` には `Product` や `equals` のための合成 `DEFDEF` が多数含まれており、`Leaf.tasty` に `18` 個、`Node.tasty` に `20` 個（加えて各 `CASEDEF` が `6` 個と `8` 個、`MATCH` が `3` 個ずつ）が生成される。
第三に、`Bench.tasty` には `MATCH`、`CASEDEF`、`UNAPPLY`、`APPLIEDtpt`、`TYPEPARAM` などの未降下ノードがそのまま残るため、`.tasty` 直接接続では型消去、パターンマッチ分解、ミックスイン、ラムダリフティングを Rust 側で再実装する負担が生じる。

対照的に、S2 の `scalac` プラグイン方式では `scalac` 自体の実行時間（基底 `6.790 s`、プラグイン有効時 `6.655 s`）に対して追加のオーバーヘッドがほぼゼロであり、`Case` や末尾再帰のテストを `7,110 B` の Wasm と `12,356 B` の ARM64 `.o` へ変換して `5000051025` と `5000050000` を正しく計算できた。
ただし、`MoveStatics` 後の AST には注意点も 2 つ確認された。
ひとつは、`scalac` の `TailRec` フェーズが末尾再帰 `sumAcc` を可変ローカル変数と `WhileDo` / `Labeled` / `Return` へ書き換え済みである点、`PatternMatcher` フェーズが `match` を `isInstanceOf` + `unapply` + `_1`/`_2` 呼び出しへ展開済みである点である（`Bench.scala` で `tailrec_while_loops_recovered: 1`、`pattern_matches_reconstructed: 1`）。
もうひとつは、`Probe.scala` で観測した 3 点、すなわち可変クラスフィールド `var value` のインプレース更新 `Assign`、ラムダクロージャ `$anonfun` に `Synthetic` フラグが付く点、および `try` / `catch`（`Try` ノード）の扱いであり、プラグイン側で `PatternMatcher` 前後の適切なフェーズを選ぶか、`Synthetic` メソッドを `MakeClosure` として取り込む必要がある。

## 推奨方針

以上の実測結果から、`mimoid` が Haskell と Scala を本番レベルでサポートするための接続方針を次のとおり推奨する。

- **Haskell は H1（GHC Core から `mCore` への接続）を採用する**: GHC 側で型クラス特殊化とワーカーおよびラッパー変換を終えた Core を `mCore` へ渡し、`mimoid` 側の自動 CPS、トランポリン、再利用解析をそのまま活用する。プラグインロード時間（`+1.7 s`）を避けたい場合は、GHC プラグインを常駐プロセスまたはカスタムバイナリへまとめるか、`.hi` の `-fwrite-if-simplified-core` バイナリデコーダを補助経路として検討する。残課題は無限循環データおよび遅延サンクの選択的表現（[backend-specification-draft.md](backend-specification-draft.md) の循環評価設計との接続）である。
- **Scala は S2（`scalac` プラグインから `mCore` への接続）を採用する**: `.tasty` 直接読取（S1）は `PatternMatcher`、`Erasure`、および `Mixin` の再実装コストが高いため採用しない。代わりに `scalac` プラグインを用い、少なくとも `TailRec` や `PatternMatcher` が命令形 `WhileDo` と `isInstanceOf` 列へ壊す前の高水準な木（例えば `Typer` / `Pickler` 後かつ `PatternMatcher` / `TailRec` 前）から `Expr::Case` と純粋な末尾呼び出しを直接抽出する設計が適している。もし JVM 互換表現から型消去やミックスイン済みの木を使いたい場合は、`Synthetic` な `$anonfun` をクロージャとして取り込み、`try` / `catch` を `mimoid` の Algebraic Effect（`Handle` / `Perform`）へ、可変 `var` フィールドを状態効果または可変スロット拡張へ写像する設計が必要になる。
