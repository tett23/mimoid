# ADR 0365: 明示した Template Haskell の splice を別工程で展開する

Status: accepted-pending {"depends":["docs/adr/0358-build-upstream-test-dependency-graphs.md","docs/adr/0370-enforce-child-invocation-approvals.md"]}

## 文脈

[ADR 0183](https://github.com/tett23/mimoid/blob/1726b9d46b54f0a10393ddb0f71582c25d02cdf0/docs/adr/0183-support-the-ghc-extensions-of-golem-and-peg-hs.md)、[ADR 0189](https://github.com/tett23/mimoid/blob/1726b9d46b54f0a10393ddb0f71582c25d02cdf0/docs/adr/0189-tell-the-haskell-frontend-which-extensions-are-on.md)、[ADR 0221](https://github.com/tett23/mimoid/blob/1726b9d46b54f0a10393ddb0f71582c25d02cdf0/docs/adr/0221-support-the-rest-of-ghc2021.md) は、Template Haskell を処理の対象から外してきた。
[ADR 0357](0357-run-pinned-popular-library-test-suites.md) の上流試験には、コンパイル時に Haskell の式や宣言を作る splice を使うものがある。
その試験を対象に加えるには、splice の実行を誰が許可し、その出力をどう検証してコンパイルに渡すかを決める必要がある。

## 調査した事項

固定版 optparse-applicative `a6ca1a25bfad06f660cd67df75349cfcda567a8f` の試験入口には、トップレベルの宣言 splice `return []` と、式 splice `$(quickCheckAll)` がある。
`mimoid-hs <tests/test.hs> <同梱の依存ソース32本> --emit exe --target aarch64-apple-darwin -o <出力>` は、1250 行目の式 splice に `TemplateHaskell syntax is not supported (ADR 0189)` を出し、終了コード 1 を返した。
この実行では QuickCheck などの外部依存を渡しておらず、展開や試験の起動には到達していない。
`return []` の位置に診断が無かったことから、その宣言 splice が機能したとは判断できない。 [tests/test.hs](https://github.com/pcapriotti/optparse-applicative/blob/a6ca1a25bfad06f660cd67df75349cfcda567a8f/tests/test.hs#L1246)

宣言グループを閉じる `return []` と、その前に置いた `earlier :: Int` を `reify` して参照する式 splice を持つ独立 fixture を用意した。
`ghc -v0 -fforce-recomp -outputdir <一時ディレクトリ> SpliceGroup.hs -o <出力>` は終了コード 0 を返し、実行結果は `42` だった。
同じ fixture から `return []` を取り除くと、GHC 9.14.1 は `earlier` が `reify` の型環境にないと報告して終了コード 1 を返した。
`mimoid-hs SpliceGroup.hs --emit mcor -o <出力>` は式 splice に optparse-applicative の試験と同じ診断を出して終了コード 1 を返した。
この fixture は固定版 optparse-applicative の QuickCheck 展開を再現するものではなく、独立した式と宣言の境界だけを確かめた。

## 実装すること

Template Haskell は、許可されたパッケージの準備工程に限って展開する。
準備工程は [ADR 0358](0358-build-upstream-test-dependency-graphs.md) の固定ソースと依存グラフを入力に取り、版を固定した GHC のアダプターで splice を展開する。
初期対象は宣言グループを閉じる空の宣言 splice と、`quickCheckAll` のように通常の式を生成する非型付き式 splice とする。
GHC が扱った宣言グループと修飾名を保ち、選んだモジュールの展開済みソースを専用の出力ディレクトリに書く。
宣言グループの違いにより実行時の名前解決やインスタンス選択が変わるソースを、展開後の表現で保てない場合は、準備の段階で拒む。
GHC のログから宣言を切り出したり、splice の字面を文字列置換したりする方法では、名前の束縛と宣言順を検証できないため、アダプターのインターフェースに使わない。

準備工程の出力には、元ソースと展開済みソースの対応を記録する。
台帳にはパッケージ名、固定リビジョン、モジュール名、GHC の版、拡張と CPP の設定、依存グラフと入出力ファイルのダイジェストを含める。
[ADR 0358](0358-build-upstream-test-dependency-graphs.md) の実行側は、対応が一意で、入力と生成物が台帳に一致し、その台帳に許可された来歴があるときだけ展開済みソースを選ぶ。
固定生成物では、メンテナー管理の入力計画が指定する台帳と出力のダイジェストを照合する。
その場で準備する場合は、生成プロセスの書き込み先から隔離された記録に、実行側が承認済み工程の実行 ID と台帳のダイジェストを保存し、利用時に照合する。
上流ソースに同梱された台帳だけでは来歴の確認にならない。
mimoid は、そのソースを通常のフロントエンドで再度パースし、名前解決と型検査を行う。
生成ソースに未対応の構文や依存が残る場合は、その診断を報告する。

### 実行の信頼境界

splice はコンパイル時に動くプログラムであり、依存パッケージ側のコードも実行されうる。
準備工程を起動できるのは、入力パッケージとコンパイル時に実行される依存の固定版をメンテナーが許可した場合に限る。
ソースの `LANGUAGE TemplateHaskell` pragma、登録簿への追加、または展開台帳の存在は、単独では許可を与えない。
[ADR 0357](0357-run-pinned-popular-library-test-suites.md) の標準実行は準備工程を自動で起動しない。

準備工程は、ホストから分離されたプロセスで実行する。
固定ソース、依存、ツールチェーンだけを読み取り専用で見せ、書き込み先は専用の出力と一時領域に制限する。
ネットワーク、ホストの認証情報、ワークスペースへの書き込みを許可しない。
権限と時間制限を起動前に確かめられない環境では準備を実行せず、未準備として記録する。
通常の `mimoid-hs` に未展開のソースを直接渡したときは、既存の [ADR 0189](https://github.com/tett23/mimoid/blob/1726b9d46b54f0a10393ddb0f71582c25d02cdf0/docs/adr/0189-tell-the-haskell-frontend-which-extensions-are-on.md) の診断を適用する。
採択時には、[ADR 0183](https://github.com/tett23/mimoid/blob/1726b9d46b54f0a10393ddb0f71582c25d02cdf0/docs/adr/0183-support-the-ghc-extensions-of-golem-and-peg-hs.md) と [ADR 0221](https://github.com/tett23/mimoid/blob/1726b9d46b54f0a10393ddb0f71582c25d02cdf0/docs/adr/0221-support-the-rest-of-ghc2021.md) の Template Haskell の対象外の範囲に、明示的な準備工程を加えたことをステータスに記録する。

### 採択前に確かめること

構造化した取得点の候補は、GHC 9.14.1 の `GHC.Driver.Hooks.runMetaHook` である。
この版の `GHC.Types.Meta` は、`metaRequestE defaultRunMeta` と `metaRequestD defaultRunMeta` を通じて、式と宣言を `GhcPs` の AST として受け取るインターフェースを公開している。
型は `ghci -ignore-dot-ghci -v0` で `:set -package ghc`、`:browse GHC.Types.Meta` と `:info defaultRunMeta` を実行して確認した。
GHC の取得点からソースを生成し、再コンパイルするアダプターは未検証である。 [GHC.Types.Meta](https://downloads.haskell.org/~ghc/9.14.2-rc1/docs/libraries/ghc-9.14.1.20260728/GHC-Types-Meta.html) · [GHC.Tc.Gen.Splice](https://downloads.haskell.org/ghc/9.14.1/docs/libraries/ghc-9.14.1-da80/src/GHC.Tc.Gen.Splice.html)

採択前に、この候補で式と宣言の AST、元の範囲、GHC が解決した名前の同一性を採取する。
生成したソースを GHC と mimoid に戻し、`return []` の前の名前だけが `reify` から見える fixture と、生成側と利用側に同名の束縛がある捕捉の fixture で、元の GHC 実行との結果の一致を確認する。
宣言グループの順序が変わった場合と、元の GHC が `reify` で拒む場合は成功と扱わない。
名前の同一性や宣言グループの意味を保てなければ、採択前に扱う入力を絞るか、この取得方式を見直す。

### CLI の呼び出しとヘルプ

準備工程は明示して呼び出す独立したコマンドとして提供する。
`<plan>` は [ADR 0358](0358-build-upstream-test-dependency-graphs.md) の入力計画、`<policy>` は固定版を列挙したメンテナー管理の許可ファイルである。

```text
$ mimoid-hs-prepare-splices --help
usage: mimoid-hs-prepare-splices --plan <plan> --policy <policy> --out-dir <dir>
  --plan <plan>     read pinned sources and their dependency graph
  --policy <policy> read approved input revisions for host execution
  --out-dir <dir>   write expanded sources and their provenance manifest
```

```sh
$ mimoid-hs-prepare-splices --plan optparse-tests.json --policy trusted-expansions.json --out-dir prepared-optparse
```

## 実装しないこと

mimoid のプロセス内での Template Haskell 評価、型付き splice、型・パターンの splice、任意の準引用、`DeriveLift` の対応は対象外とする。
任意の GHC プラグインを許可する契約や、サンドボックス外の入力にアクセスする splice の互換性は対象外とする。
QuickCheck を含む依存グラフの解決は [ADR 0358](0358-build-upstream-test-dependency-graphs.md) の範囲とする。

## 不変条件

- I1: 許可と実行隔離のいずれかが欠けるときは、コンパイル時のコードを起動しない。
- I2: 展開済みソースは、入力と生成物が台帳に一致し、メンテナー管理のダイジェスト指定または承認済み工程の実行記録で台帳の来歴が確認できるときに限り選ぶ。
- I3: 展開後のソースにも通常の名前解決と型検査が適用される。
- I4: 通常のコンパイルに未展開の splice を渡したときは、既存の場所つきの診断を返す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 素の `mimoid-hs` に未展開の式 splice を渡す | 起動せず、元の場所を指す | I1, I4 |
| 準備指示があるが許可の一覧に依存の固定版がない | 展開を起動せず、未許可の依存を報告する | I1 |
| 固定版が許可された fixture の空の宣言 splice と式 splice | 展開ソースを生成して型検査する | I1, I2, I3 |
| 台帳作成後に入力の1バイトまたは生成物の1バイトを変える | 生成物を選ぶ前に拒む | I2 |
| 上流が同梱した、入力と生成物のハッシュが一致する未知の台帳 | 来歴を確認できないため拒む | I2 |
| 展開物に未定義の名前が残る | 通常の名前解決の誤りを返す | I3 |

## 受けいれ条件

- A1: 支援対象の純粋な fixture に宣言グループをまたぐ式 splice を置き、準備後に mimoid で実行し、固定版 GHC と結果が一致する。
- A2: 未許可と隔離を構成できない場合の両方で、起動回数が 0 になる。許可した検証用 fixture からワークスペースや外部ネットワークへのアクセスを試みた場合は、隔離が拒む。
- A3: 依存の解決と実行許可が揃った固定版 optparse-applicative で、`tests/test.hs` の二つの対象 splice を準備し、生成物を mimoid のフロントエンドに渡す。展開で取り出した `prop_` の名前を固定版 GHC の展開結果と照合する。元の式 splice の診断を解消し、現れた次の診断または試験の実行結果を [ADR 0357](0357-run-pinned-popular-library-test-suites.md) の記録に残す。

## テスト設計

`adr0365_i1_i2_i3_i4_*` は、個別の不変条件に対応する fixture として、上表の境界を検査する。
`adr0365_a1_*` は、出力が `42` になる fixture を使う。
`adr0365_a2_*` は、実行許可の判定と隔離の契約を、実行回数とアクセス結果で調べる。
`adr0365_a3_*` は、依存と隔離を利用できる固定版の検証環境で実行し、展開ステップの結果とコンパイラの結果を別々に記録する。

## トレードオフ

GHC に展開を任せると、対象の Haskell 構文の名前解決と宣言グループの規則を利用できる。
固定版の GHC アダプターと、依存の実行を制限する環境が要る。
通常のコンパイルで新たなコードを実行する必要はなく、準備の許可と生成物の再利用を明示できる。

## 参考文献

- [GHC User’s Guide — Template Haskell](https://ghc.gitlab.haskell.org/ghc/doc/users_guide/exts/template_haskell.html)
- [QuickCheck 2.16 — Test.QuickCheck.All](https://hackage.haskell.org/package/QuickCheck-2.16.0.0/docs/Test-QuickCheck-All.html)
