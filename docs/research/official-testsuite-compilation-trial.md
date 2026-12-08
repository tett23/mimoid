# 公式コンパイラテストスイートを用いた GHC と Scala 3 のコンパイル検証

本文書は、[Haskell と Scala の PoC 実装による接続方式の実測評価](haskell-and-scala-poc-evaluation.md)で選定した 2 つの接続方式（GHC 9.14.1 `LatePlugin` Core JSON と Scala 3.5.1 `StandardPlugin`）を公式コンパイラのテストスイートへ適用し、`mimoid` でコンパイルできるまで反復改善して得られた知見をまとめた報告である。

## 対象テストと評価基準

公式コンパイラの多様な構文や最適化結果を網羅するため、GHC と Scala 3 の各テストスイートから 25 本ずつ、合計 50 本の実テストプログラムを選定した。
GHC は `simplCore/should_run` から 12 本（`simplrun001`–`005` および `007`–`011`、`NumConstantFolding`、`SeqRule`）、`deSugar/should_run` から 8 本（`DsLambdaCase`、`DsMultiWayIf`、`DsStrictData`、`DsStrictLet`、`dsrun001`–`004`）、`numeric/should_run` から 5 本（`add2`、`arith001`、`arith002`、`arith005`、`arith006`）を用いた。
Scala 3 は `tests/run` から 25 本（`HelloWorld`、`boolexprs`、`boolord`、`boehm-berarducci`、`tailrec-return`、`enum-Tree`、`enum-nat`、`enum-List1`、`enum-List2`、`enum-Option`、`enum-Option1`、`enum-Color`、`Lazies1`、`Lazies2`、`1938`、`1938-2`、`3179`、`9416`、`25206`、`26071`、`gadts`、`binaryLiterals`、`absoverride`、`PrivateAnd`、`StackMap`）を用いた。

評価は現実的な達成度を誇張なく示すため 2 段階で計測した。
第一段階（Tier A）は `main` 以外の純粋定義だけを対象とし、外部ランタイムや標準ライブラリへのシムを一切許さずに `Wasm32UnknownUnknown` と `Aarch64AppleDarwin` の双方へコンパイルできる割合である。
第二段階（Tier B）は GHC の `base` や Scala の標準ライブラリおよび JVM 呼び出しをシムで受けたうえで、モジュール全体の AST を `mimoid` へ降下させ Wasm と ARM64 `.o` の双方を生成できる割合である。

## 反復改善で特定し解消した課題

初期の PoC 変換器では GHC 21/25 と Scala 23/25 でエラーが発生したが、失敗原因を 1 件ずつ調査してプラグインと変換器を拡張した結果、両言語とも 25/25 の構造コンパイルに到達した。

### GHC Core 側で解消した課題と `mimoid` 本体のバグ発見

GHC 側では最初に 4 件の未定義変数または未解決呼び出しエラー（`DsStrictData`、`simplrun004`、`simplrun005`、`simplrun009`）が発生し、原因調査から次の 4 点を修正および発見した。

1. **多段ネストのラムダにおける `mcore.rs` の自由変数捕捉漏れ（`simplrun004`、`simplrun005`、`simplrun009`、`DsStrictData`）**: `CoreExpr::Lam` を [ast.rs](../../src/ast.rs) の `Alt.wheres` へ写像したところ、[mcore.rs](../../src/mcore.rs) の `lower_equation_group` が外側の `outer_scope` を引き継がないため、2 段以上ネストしたラムダ内で外側のパラメータや辞書引数が未定義変数になる問題を確認した。この制約を回避するため、PoC 変換器側で明示的なトップレベルへのラムダリフティングとキャプチャ引数の部分適用（`CoreExpr::Closure` 生成）を実装し、4 件すべてを通過させた。
2. **外部データコンストラクタの自動収集**: `cg_tycons` には自モジュール定義の型しか含まれないため、`cg_binds` 全体を走査して `(,)`、`(#,#)`、`Just`、`Nothing`、`Left`、`Right`、`[]`、`:`、`IS`、`IP`、`IN`、`SrcLoc` などの外部 `DataCon` と `TyCon` を収集し、`mimoid` 組み込みコンストラクタとの重複を除いて宣言するようにした。
3. **`Main.main` と `:Main.main` の名前衝突**: GHC が生成する実行エントリラッパ `:Main.main` も `OccName` が `main`であるため、`nameModule_maybe` を見てラッパ側を別名へ分離した。
4. **空分岐 `case ... of {}` とプリミティブ拡充**: 底値（`error` や `patError`）を受ける空の `alts`、文字列と浮動小数リテラル、および `plusWord#` や `intToInt32#` などのアンボックス演算に対応した。

### Scala 3 側で解消した課題

Scala 3 側では最初に 2 件（`3179` と `enum-Option1`）が失敗したが、次の 3 点を改善して全件を通過させた。

1. **`typeop` に包まれたパターン分解変数の取りこぼし（`enum-Option1`）**: `Some1.unapply(...)._1.asInstanceOf[String]` のように `._1` が `TypeApply` 経由の `typeop` に包まれると束縛変数 `sc_x` が抜けるため、パターン束縛の抽出時に `typeop` を剥ぐ処理を入れた。
2. **シングルトンオブジェクト比較と ADT 照合の誤判定（`3179`）**: `if (Test == x1)` のようなシングルトン比較をコンストラクタ照合と誤認しないよう、コンストラクタ登録テーブルに存在する場合だけを `Expr::Case` へ復元するよう修正した。
3. **`enum` 定数比較、短絡論理演算、および `$anonfun` 出力**: `True == x` 型の列挙値比較、`&&` / `||` / `unary_!`、および `Synthetic` フラグ付き `$anonfun` メソッドの出力を追加した。

## 最終計測結果

改善後の変換器で 50 本の公式テストを `Wasm32UnknownUnknown` および `Aarch64AppleDarwin`（`EmitKind::Obj`）へコンパイルした結果は次のとおりである。

| 指標 | GHC 9.14.1 (`should_run` 25 本) | Scala 3.5.1 (`tests/run` 25 本) |
| --- | --- | --- |
| 公式フロントエンド出力成功数 | `25 / 25` (`rc=0`) | `25 / 25` (`rc=0`) |
| Tier A 合格数（純粋定義、シムなし） | `1 / 25` (`simplrun003`) | `10 / 25` |
| Tier B 合格数（シム込み、Wasm と ARM64 生成） | `25 / 25` (100%) | `25 / 25` (100%) |
| `mimoid` 合計コンパイル時間（Wasm + ARM64） | `69.16 ms` | `23.24 ms` |
| [ADR 0004](../adr/0004-auto-trampoline-fallback.md) 自動 CPS 変換数 | `29` 関数 | `2` 関数 |
| [ADR 0004](../adr/0004-auto-trampoline-fallback.md) トランポリン変換箇所 | `101` 箇所 | `9` 箇所 |
| 生成コードから抽出した外部依存上位 | `runMainIO1` (25), `hPutStr2` (24), `stdout` (24), `unpackAppendCString#` (7) | `println` (10), `Scala3RunTime` / `assertFailed` (6), `.<init>` (5), `.apply` (5) |

Tier B で構造コンパイルを通過したテストでも、単一整数と不変データモデルを超える言語機能の利用が次の件数で検出された。
GHC 側では `Float/Double literal` が `3` 件（`arith001`、`arith005`、`arith006`）検出され、さらに `24` 本が `base` の IO と文字列整形（`hPutStr2`、`itos`、`unpackAppendCString#`）または多倍長整数（`integerAdd`）へ依存していた。
Scala 3 側では `Scala Closure ($anonfun)` が `5` 件、`Mutable var assign` が `3` 件、`try/catch exception handler` が `3` 件、`Tree node 'Super'` が `1` 件、`Tree node 'while'` が `1` 件検出された。

## 実行検証から得られた意味論上の注意点

コンパイル後の Wasm バイナリを Node.js v26.13.1 上で実際に呼び出したところ、出力の意味的再現性に関して重要な対比が得られた。
GHC 側では `ghc_simplrun003.wasm` の `hs_hs_wf(2)` が正常終了してタプル構造体 `UTuple2(1, 2)` のヒープアドレス（`1024n`）を返し、`NumConstantFolding`、`simplrun005`、および `simplrun010` などの高階関数や非末尾再帰も [ADR 0004](../adr/0004-auto-trampoline-fallback.md) の CPS 変換（計 `29` 関数、`101` 箇所）を経て安定して降下した。

一方、Scala 3 の `scala_tailrec-return.wasm` で `sc_isEvenReturn(8)` と `sc_isEvenReturn(7)` を呼び出すと、ともに `0n` を返した。
これは `scalac` の `TailRec` フェーズが `Return` を二重に入れ子にした命令形コード（`ret(isEvenReturn, ret(isEvenReturn, if ...))`）を出力し、PoC の `WhileDo` 逆変換が外側の 1 段だけを外して残りをフォールバックさせたためである。
この結果により、`MoveStatics` 後の `WhileDo` / `Labeled` からのパターンマッチ復元は脆弱であり、Scala フロントエンドは `PatternMatcher` と `TailRec` が走る前の高水準 AST フェーズで接続すべきであるという[前回の結論](haskell-and-scala-poc-evaluation.md)がさらに強く裏付けられた。

## 今後の `mimoid` 側で必要な拡張事項

公式テストスイートをシムなしで実行可能（Tier A 率および実実行一致率の引き上げ）にするには、次の拡張を順に ADR 化して `mimoid` 本体へ取り込む必要がある。

1. **`mcore.rs` の多段ネスト `Alt.wheres` における外縁スコープ捕捉の修正**: 調査で判明した [mcore.rs](../../src/mcore.rs) の `lower_equation_group` における自由変数捕捉漏れを修正し、フロントエンド側での自前ラムダリフティングを不要にする。
2. **標準ライブラリ最小ランタイムと配列、文字列、および浮動小数の基本表現**: `hPutStr2` / `println` の WASI stdout 接続、`itos` / 文字列連結、任意精度整数または固定幅整数と Word プリミティブ、`Double`/`Float`（IEEE-754 f64）をサポートする。
3. **不変範囲を超える構文（`try`/`catch`、可変 `var` フィールド、JVM クロージャ）の橋渡し**: `try` / `catch` を `mimoid` の Algebraic Effect（`Handle` / `Perform`）へ写像し、`var` フィールドを可変参照または状態効果で表現する。
