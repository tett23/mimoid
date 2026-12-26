# ADR 0361: 制約つきの Haskell の構築子で `deriving Typeable` を受け付ける

Status: accepted-pending

## 文脈

[ADR 0357](0357-run-pinned-popular-library-test-suites.md) の固定版試験を準備すると、Haskell のファイルを単独でコンパイルしたときに出る import の誤りの先にも、言語機能による停止が見つかった。
同じパッケージのソースをまとめる責務は [ADR 0358](0358-build-upstream-test-dependency-graphs.md) に置く。
この提案では、Haxl で見つかった `Typeable` の導出時の拒否を直し、parsec の `Data` と Haxl の `RebindableSyntax` を、既存の提案を実装したときの試験に加える。

## 調査した事項

固定版のソースで、入口だけを指定した実行と、同じパッケージ内の import をたどって得たソースをすべて渡した実行を比較した。
mimoid はコミット [`1726b9d46b54`](https://github.com/tett23/mimoid/commit/1726b9d46b54f0a10393ddb0f71582c25d02cdf0) の試験用ビルドを使った。
ライブラリには `mimoid-hs <入口> <依存ソース…> --emit mcor -o <出力>` を使った。
試験には `mimoid-hs <入口> <依存ソース…> --emit exe --target aarch64-apple-darwin -o <出力>` を使った。
Haxl には Cabal の既定の `-XTypeOperators` を足した。
入力数に入口を含め、外部パッケージのソースは渡していない。

| 固定版の入口 | 単独の診断 | 同梱ソースを明示したときの最初の診断 |
| --- | --- | --- |
| parsec `6845fdd1` の `Text.Parsec` | `Text.Parsec.Combinator` が見つからない | 6 ファイルで `deriving Data is not supported (ADR 0221)`。7 ファイルを渡した試験 `issue127.hs` も同じ。 [Pos.hs](https://github.com/haskell/parsec/blob/6845fdd1cad92717f6a03cf3975b16c3ec7727cd/src/Text/Parsec/Pos.hs#L44) |
| Haxl `b33c1c1f` の `Haxl.Core` | `Haxl.Core.StateStore` が見つからない | 17 ファイルで `MemoKey` の構築子に型変数か文脈があるため導出できない。 [Memo.hs](https://github.com/meta/Haxl/blob/b33c1c1f132fa1d704cc0f7b6233f9c86bb50afe/Haxl/Core/Memo.hs#L381) |
| Haxl `b33c1c1f` の試験 `TestMain.hs` | 未計測 | 45 ファイルで `extension RebindableSyntax is not supported (ADR 0189)`。 [TestExampleDataSource.hs](https://github.com/meta/Haxl/blob/b33c1c1f132fa1d704cc0f7b6233f9c86bb50afe/tests/TestExampleDataSource.hs#L9) |

Haxl の `MemoKey` は、結果型の引数を絞らない GADT 構文の構築子に制約を付け、そのデータ宣言に `deriving Typeable` を添える。
その後の行に `deriving instance Eq (MemoKey k a)` がある。
この形をローカルの `Hash` クラスで再現したところ、GHC 9.14.1 ではネイティブ実行結果が `[True,False]` になった。
同じソースを mimoid に渡すと構築子の文脈を理由に拒まれ、付随する `deriving Typeable` 一行を除くとネイティブ実行結果が `[True,False]` になった。
構築子が `Eq k` だけを要求する形でも、同じ一行の有無で再現した。

拒否する箇所は `add_derived_instances` の冒頭にあるデータ宣言ごとの検査である。
付随する導出が一つでもあれば、クラスを選ぶ前に構築子の文脈を見て拒む。
一方、クラスを選んだ後の `derive` は `Typeable` 用のインスタンスコードを作らない。
独立に作った負例 `data Hidden where Hide :: Eq a => a -> Hidden` の `deriving instance Eq Hidden` は、左右の存在型の変数が一致しないため GHC 9.14.1 と mimoid の両方が拒んだ。 [derive.rs](https://github.com/tett23/mimoid/blob/1726b9d46b54f0a10393ddb0f71582c25d02cdf0/languages/haskell/src/derive.rs#L661) · [検査の位置](https://github.com/tett23/mimoid/blob/1726b9d46b54f0a10393ddb0f71582c25d02cdf0/languages/haskell/src/derive.rs#L794)

## 実装すること

付随する導出をクラスごとに判定する。
既存の `Typeable` の扱いで生成コードが不要と決まる場合は、そのクラスに構築子の文脈を理由とする生成時の制限を適用しない。
同じ宣言の別のクラスがコードを生成する場合は、そのクラスの既存の制限を適用する。
`Typeable` の型引数や導出戦略の検査には既存の判定を使う。

構築子の型と辞書の表現は [ADR 0183](https://github.com/tett23/mimoid/blob/1726b9d46b54f0a10393ddb0f71582c25d02cdf0/docs/adr/0183-support-the-ghc-extensions-of-golem-and-peg-hs.md#8-存在型と-gadtsyntax) に従う。
standalone deriving で作る `Eq` は既存の型検査を通す。
型の等しさを証明できない二つのフィールドを、導出のために同じ型として扱う規則は加えない。

parsec の `Data` と Haxl の `RebindableSyntax` は、提案中の `.wip/0341-support-the-haskell-extensions-that-golem-packages-need.md` の 3 節と 5 節で設計されている。
その提案の採択と対象機能の実装を前提とする結合試験を加える。
[ADR 0189](https://github.com/tett23/mimoid/blob/1726b9d46b54f0a10393ddb0f71582c25d02cdf0/docs/adr/0189-tell-the-haskell-frontend-which-extensions-are-on.md) の `RebindableSyntax` の分類と [ADR 0221](https://github.com/tett23/mimoid/blob/1726b9d46b54f0a10393ddb0f71582c25d02cdf0/docs/adr/0221-support-the-rest-of-ghc2021.md) の `Data` 導出の対象範囲は、その提案が扱う。

## 実装しないこと

結果型の引数を絞る GADT、型の等しさを導く仕組み、任意のクラスの存在型向け導出は、この提案の範囲外とする。
`DeriveAnyClass`、`DerivingVia`、`QuantifiedConstraints`、`ImplicitParams` は `.wip/0342-add-deriving-and-constraint-extensions-to-haskell.md` に委ねる。
Template Haskell の準備工程は [ADR 0365](0365-prepare-explicit-haskell-splice-expansions.md) に委ねる。
upstream の試験全体の通過は、依存パッケージと残る診断を含む別の条件である。

## 不変条件

- I1: 既存の判定で生成コードが不要な `deriving Typeable` を、対応済みの構築子の文脈だけを理由に拒まない。
- I2: コードを生成する導出の制限と型検査は、同じ型に `deriving Typeable` が付いても適用する。
- I3: 構築子のパターンで束縛した存在型は、別のパターンで束縛した存在型と区別し、等しさの根拠なしに比較しない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 添付の導出なしと `deriving Typeable` だけを添付した同じ `Key` | 両方をコンパイルし、同じ比較結果を返す | I1 |
| `deriving Typeable` と、制限により拒む生成付きの導出を同じ宣言に書いた `Key` | 生成付きの導出を拒む | I2 |
| 左右のパターンが互いに独立した存在型を束縛する `Eq Hidden` | 型の誤りを報告する | I2, I3 |

## 受けいれ条件

- A1: `MemoKey` の形を写した fixture で、付随した `Typeable` と standalone `Eq` をコンパイルする。等しいキーと異なるキーの比較結果を GHC 9.14.1 と比較する。
- A2: parsec の固定版 `src/Text/Parsec/Pos.hs` とその依存をコンパイルし、導出した `Data` から得る構築子名とフィールドの巡回結果が GHC 9.14.1 に一致する。この試験は `.wip/0341-support-the-haskell-extensions-that-golem-packages-need.md` の 3 節の実装後に有効になる。
- A3: Haxl の固定版 `tests/TestExampleDataSource.hs` が使う `Haxl.Prelude` からの unqualified import と `Prelude ()` の形を fixture に写し、`do` が前者から来た `(>>=)` と `(>>)` を呼ぶことを GHC 9.14.1 と比較する。この試験は同提案の 5 節の実装後に有効になる。

## テスト設計

`adr0361_i1_i2_i3_*` と `adr0361_a1_*` を Haskell のフロントエンドの回帰試験に置く。
ネイティブと Wasm で成功例の出力を比較し、拒否例では診断と失敗の終了コードを確かめる。
`adr0361_a2_*` と `adr0361_a3_*` は、対応する既存提案の機能が使える版で実行する。
固定版の試験全体は [ADR 0357](0357-run-pinned-popular-library-test-suites.md) の記録に残し、最初の阻害要因が解消した後に現れた診断も記録する。

## トレードオフ

生成しないクラスを先に扱うと、構築子の辞書表現を変えずに Haxl の当該宣言を進められる。
複数のクラスを添えた場合にも既存の生成時の制限が適用されるよう、クラスごとに判定する試験が要る。

## 参考文献

- [GHC User’s Guide — Stand-alone deriving declarations](https://ghc.gitlab.haskell.org/ghc/doc/users_guide/exts/standalone_deriving.html)
- [GHC User’s Guide — Generalised Algebraic Data Types](https://ghc.gitlab.haskell.org/ghc/doc/users_guide/exts/gadt.html)
- [GHC User’s Guide — Rebindable syntax and the implicit Prelude import](https://ghc.gitlab.haskell.org/ghc/doc/users_guide/exts/rebindable_syntax.html)
