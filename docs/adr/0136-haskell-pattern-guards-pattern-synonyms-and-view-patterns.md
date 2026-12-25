# ADR 0136: Haskell フロントエンドにおける PatternGuards、PatternSynonyms、ViewPatterns の対応

Status: superseded [{"part":"パターンシノニムの組み立ての定義の、引数の数の検査","by":["docs/adr/0202-add-haskell-data-time-and-data-fixed.md"],"kind":"replace"},{"part":"`ViewPat` を、`BracketedExpr` の `p == 1` のときだけ受理する決定","by":["docs/adr/0288-scope-view-patterns-in-bindings.md"],"kind":"replace"}]

## 文脈

`tett23/emet` は `StrictHaskell2010` の安全性を保ったまま `tett23/peg-hs` のパッケージ群を取り込む方針であり、すでに `PatternSynonyms` と `ViewPatterns` を安全な構文糖衣として許可している（`tett23/emet ADR 0111`）。
しかし、`mimoid` の現行 `Haskell.hpeg` と `mimoid-hs` コンパイラ（`languages/haskell/`）は、Haskell 2010 標準の `PatternGuards` に加えて、`PatternSynonyms` と `ViewPatterns` に未対応である。

このため、`tett23/peg-hs` の 3 パッケージ（`peg-grammar`、`peg-codegen`、`peg-lsp`）の `src/` 配下にある 30 個の `.hs` ファイルを無改造でパースおよびコンパイルできない。
本 ADR では、`tett23/peg-hs` の全 30 `.hs` ファイルを構文エラーなくパースできるようにし、さらに 3 機能すべてを型検査・降下・実行まで動作させるための文法とコンパイラの変更を定める。

## 調査した事項

`tett23/peg-hs` リビジョン `671b3a6e13bb5f19a1448b9944cf271add9ded14` の `packages/{peg-grammar,peg-codegen,peg-lsp}/src` 配下の 30 `.hs` ファイルに対して、現行 `languages/haskell/grammar/Haskell.hpeg` と `$HOME/.local/opt/emet-peg-hs-3ec8b81/bin/peg-hs parse --interpret` で構文解析を実行した結果は次のとおりである。

| パッケージ | ファイル数 | 成功 | 失敗 |
| --- | ---: | ---: | ---: |
| `peg-grammar/src` | 23 | 9 | 14 |
| `peg-codegen/src` | 1 | 0 | 1 |
| `peg-lsp/src` | 6 | 4 | 2 |
| 合計 | 30 | 13 | 17 |

失敗している 17 ファイルは、以下の 3 機能に由来する構文を含む。

- `PatternGuards`: `Peg/Grammar/Assemble.hs:75-76, 83-85, 488-490`、`Peg/Grammar.hs:397-398`、`Peg/Grammar/Types.hs:282-284, 323-326, 427`、`Peg/Codegen.hs:637, 984`、`Peg/Lsp/Interpret.hs:70` のように、カンマ区切りの複数ガード、`pat <- expr` パターンガード、および `let` ガードを使用する。
- `PatternSynonyms`: `Peg/Grammar.hs:275-277` が型注釈、`<-` 定義、レコード形式 `{diagLoc, diagMessage}`、および `where` 節による明示的な双方向定義（`pattern Diagnostic {diagLoc, diagMessage} <- DiagnosticWith diagLoc (renderMessage lineColumn -> diagMessage) where Diagnostic loc message = DiagnosticWith loc [Words message]`）を使用する。
- `ViewPatterns`: `Peg/Grammar.hs:276` が `(renderMessage lineColumn -> diagMessage)` のビューパターンを使用する。

既存の `languages/haskell/grammar/Haskell.hpeg` では、`GuardedRhs` と `GuardedCaseRhs` が単一の `Expr(i, 0)` しか受理せず、`TopDecl` に `PatternSynDecl` が存在せず、`BracketedExpr` にビューパターン規則が存在しない。
一方、既存の `languages/haskell/src/infer.rs` と `languages/haskell/src/lower.rs` は `LetDecl` ブロックの `local_bindings` / `local_group`、ガード分岐の `join_expr` / `jump_expr`、およびクロスモジュール `CtorInfo` / `ValInfo` 解決の仕組みをすでに備えているため、外部クレートを追加せずに 3 機能を実装できる。

## 実装すること

1. **`Haskell.hpeg` の文法拡張**:
   - `GuardedRhs` と `GuardedCaseRhs` の単一ガード式を `GuardList(i)`（カンマ区切りの `Guard(i)` 列）に置き換え、`Guard(i)` に `let` ガード（`Kw<'let'> Block(4) !Kw<'in'>`）、パターンガード（`Expr(i, 1) Sym<'<-'> Cont(i) Expr(i, 0)`）、および真偽値ガード（`Expr(i, 0)`）を追加する。
   - `pattern` を予約語 `ReservedWord` に追加せず文脈依存キーワード `Kw<'pattern'>` とし、`TopDecl`（`TypeSig` および `FunBind` より前）に `PatternSynDecl(i)` を追加する。型注釈（`pattern ConId :: TypeExpr`）、単方向（`<-`）、暗黙双方向（`=`）、明示双方向（`<- ... where ...`）、およびレコード形式（`{f1, f2}`）を受理する。
   - `ViewPat <- Expr(0, 0) Sym<'->'> Expr(0, 1)` を追加し、`BracketedExpr(p)` の `p == 1`（パターン文脈）において単独ビューパターンおよびタプル内のビューパターンを受理する。

2. **型推論（`languages/haskell/src/infer.rs`）**:
   - `check_guards` ヘルパーを追加し、`if_expr`、`case_alt`、`fun_rhs` のガード検査を統一する。`pat <- expr` ガードで導入された束縛と `let` ガードの束縛を、後続のガードおよび本体式へスコープ伝播させる。
   - `PatSynInfo` を `Scope`、`ModIface`、`Program`、`TypeInfo` に追加し、トップレベルの `PatternSynDecl` から型注釈、パターン RHS、任意 `where` ビルダー、レコードフィールドセレクタ、および双方向時の値コンストラクタ（`ValKind::Fn`）を登録する。
   - `pat_simple` と `ctor_pat` で通常コンストラクタに加えてパターンシノニムとレコードパターンシノニムを解決し、ビューパターンではビュー関数の引数型をスクルティニ型と、戻り値型を内側パターン型と単一化する。
   - `ExportList` の `ExportSub` でパターンシノニム名とフィールドセレクタ名が指定された場合、モジュール境界越しに `ModIface.pat_syns` と関連値を公開する。

3. **降下（`languages/haskell/src/lower.rs`）**:
   - `Pat` に `View(CstNode, Box<Pat>)` と `Syn(String, usize, Vec<Pat>)` を追加する。
   - `guards` と `lower_guard_list` を実装し、`pat <- expr` のパターン照合失敗および真偽値ガードの偽の双方で、同一ガード節の後続ガードをスキップして次のガード節のジョインラベル（または外側の `fail`）へジャンプさせる。
   - 各 `PatternSynDecl` に対してマッチャ関数 `<sym>__match`（0 引数は `Bool`、1 引数は `Maybe a`、k>=2 引数は `Maybe (a1, ..., ak)` を返す）を生成する。これにより、クロスモジュール利用やビューパターンを含むパターンシノニムでも定義元モジュールの `TypeInfo` と局所ヘルパーを保ったまま動作する。
   - 双方向パターンシノニム（`=` または `<- ... where ...`）ではビルダー関数 `<sym>` を生成し、レコード形式ではマッチャ経由のフィールドセレクタ関数と `record_expr` でのレコード構築をサポートする。

4. **テストと仕様書の更新**:
   - `languages/haskell/tests/adr0136.rs` を追加し、3 機能すべてのコンパイル・実行と `peg-hs` の 30 `.hs` ファイルのパース成功を検証する。
   - [docs/specifications.md](../specifications.md) の Haskell フロントエンド記述を更新する。

## 実装しないこと

- `tett23/peg-hs` のソースコード変更。
- `pattern` を Haskell の予約語 `ReservedWord` に追加すること（既存の変数名 `pattern` を壊すため）。
- `StrictHaskell2010` ポリシーの変更（`PatternSynonyms` と `ViewPatterns` の許可制御は `tett23/emet` 側が担う）。
- 中置パターンシノニム（`pattern x :*: y = ...`）や存在量化制約（GADT 型シグネチャ付きパターンシノニム）など、`peg-hs` および本 ADR の要件外の拡張。
- 外部クレート依存の追加および `#[ignore]` テストの追加。

## 型とデータ構造

`languages/haskell/src/infer.rs` に次のデータ構造を追加する。

```rust
#[derive(Clone, Debug)]
pub struct PatSynInfo {
    pub name: String,
    pub module: String,
    pub params: Vec<String>,
    pub is_record: bool,
    pub match_sym: String,
    pub builder_sym: Option<String>,
    pub pat_rhs: CstNode,
    pub builder_expr: Option<(Vec<String>, CstNode)>,
    pub bidirectional: bool,
    pub scheme: Scheme,
}
```

`ModIface`、`Scope`、`Program`、`TypeInfo` には `pat_syns` マップ（または `TypeInfo` の `pat_syn_decls` と `pat_syns`）を追加する。
`languages/haskell/src/lower.rs` の `Pat` 列挙型に次のバリアントを追加する。

```rust
View(CstNode, Box<Pat>),
Syn(String, usize, Vec<Pat>),
```

`Pat::View` が `CstNode` を保持することで、降下時の `self.expr` 呼び出しが `infer::key`（バイトオフセットと規則名）で型推論結果を参照でき、先行パターンで束縛された変数も `self.locals` から参照できる。

## 不変条件

- `I1`: カンマ区切りの複数ガード、`pat <- expr` パターンガード、および `let` ガードを関数定義、`case` 分岐、およびマルチウェイ `if` で用いたとき、`pat <- expr` の照合失敗または真偽値ガードの偽は同じ節の後続ガードを評価せずに次のガード節へフォールバックする。
- `I2`: `let` ガードおよび `pat <- expr` ガードで束縛された変数は、同じガード節の後続ガードと本体式で参照でき、他のガード節には漏れない。
- `I3`: `PatternSynonyms` の型注釈、単方向（`<-`）、暗黙双方向（`=`）、明示双方向（`<- ... where ...`）、およびレコード形式（`{...}`）が型検査および実行でき、単方向パターンシノニムは式位置では未定義エラーとなる。
- `I4`: `ViewPatterns` の `(expr -> pat)` は単独パターン、コンストラクタ引数、タプル要素、ネスト、およびパターンガード内で動作し、照合時にビュー関数が評価されて戻り値に対して内側パターンが照合される。
- `I5`: `pattern` を識別子として使う既存の Haskell ソースは引き続きパースおよびコンパイルできる。
- `I6`: `tett23/peg-hs`（`671b3a6e13bb5f19a1448b9944cf271add9ded14`）の `peg-grammar/src`（23 ファイル）、`peg-codegen/src`（1 ファイル）、および `peg-lsp/src`（6 ファイル）の全 30 `.hs` ファイルが、`languages/haskell/grammar/Haskell.hpeg` で構文エラーなくパースできる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `\| Just x <- m, x > 0 = x \| otherwise = 0` に `m = Just 0` または `m = Nothing` | 次のガード節へフォールバックして `0` を返す | `I1` |
| `\| isDigit c, let d = ord c - ord '0', d < 5 = d` | `d` が後続ガードと本体で束縛され、条件不成立時は次節へ移る | `I1, I2` |
| `pattern Pair x y = (x, y)` の式利用とパターン利用 | 式・パターンの双方でタプルと等価に動作する | `I3` |
| `pattern Positive <- ((\x -> x > 0) -> True)`（単方向）を式位置で使用 | 型検査で未定義エラーになる | `I3` |
| `pattern Diagnostic {diagLoc, diagMessage} <- DiagnosticWith diagLoc (render -> diagMessage) where Diagnostic l m = DiagnosticWith l [Words m]` | パターン照合・レコード構築・フィールドセレクタでビュー評価が働く | `I3, I4` |
| `f ((\x -> x + 1) -> 10) = True` | 入力 `9` で `True` を返す | `I4` |
| `pattern :: Int -> Int; pattern x = x + 1` | `pattern` が予約語扱いされず正常にコンパイル・実行できる | `I5` |
| `peg-hs` の 30 `.hs` ファイルに `peg-hs parse --interpret` を実行 | 30 ファイルすべてが `errors: []` でパース成功する | `I6` |

## 受けいれ条件

- `A1`: `languages/haskell/grammar/Haskell.hpeg` により、`peg-grammar/src`、`peg-codegen/src`、および `peg-lsp/src` の全 30 `.hs` ファイルが構文エラーゼロでパースできる。
- `A2`: `languages/haskell/tests/adr0136.rs` が不変条件 `I1` から `I5`（および `peg-hs` が利用可能な環境での `I6`、またはシェル確認）を検証し、`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test --test adr0136 --test e2e -- --test-threads=1` が通過する。
- `A3`: 外部クレート依存の追加がなく、`./bin/skipped-tests-count` が `0` を維持する。
- `A4`: `adr-guard check-status && adr-guard check-numbers && adr-guard check-range origin/main HEAD` が通過する。

## テスト設計

`languages/haskell/tests/adr0136.rs` に次のテストを実装する。

- `adr0136_i1_pattern_guards_fallback`: `pat <- expr` ガード、カンマ区切り複数ガード、および `case` / 関数 / マルチウェイ `if` での照合失敗フォールバックを実行検証する（`I1`）。
- `adr0136_i2_let_guard_scoping`: `let` ガードおよび先行パターンガードで束縛した変数が後続ガードと本体で有効で、別ガード節には漏れないことを実行検証する（`I2`）。
- `adr0136_i3_pattern_synonyms_forms`: 型注釈、単方向（`<-`、式位置での拒否確認を含む）、暗黙双方向（`=`）、明示双方向（`<- ... where ...`）、レコード形式（構築・照合・セレクタ・`..`）、および 0 引数パターンシノニムを実行検証する（`I3`）。
- `adr0136_i4_view_patterns_evaluation`: 単独ビューパターン、タプル内ビューパターン、ネスト、コンストラクタ引数内、およびパターンガード内のビューパターンを実行検証する（`I4`）。
- `adr0136_i3_i4_record_pattern_synonym_with_view`: `Peg/Grammar.hs` の `Diagnostic` と同形のレコード＋ビューパターンシノニムを定義し、構築・照合・フィールドセレクタの動作を検証する（`I3, I4`）。
- `adr0136_i5_pattern_as_identifier`: `pattern` を関数名・引数名に使うモジュールがコンパイル・実行できることを検証する（`I5`）。

`I6`（`A1`）は、`peg-hs` バイナリを用いて 30 ファイルすべてに `peg-hs parse --interpret languages/haskell/grammar/Haskell.hpeg --format json <file>` を実行し、全ファイルで `"errors":[]` を確認する。

## トレードオフ

パターンシノニムの照合を定義元モジュール内のマッチャ関数 `<sym>__match`（`Bool` または `Maybe` を返す通常関数）に降下することで、クロスモジュール展開時の `TypeInfo` 共有や局所ヘルパーの可視性問題を回避でき、実装を小さく保てる。
一方で、`Maybe` ボックス化および関数呼び出しのわずかなオーバーヘッドが生じるが、既存のインライン化・既知コンストラクタ消去パス（`src/mcore.rs`）による削減が期待でき、まずは単純さと正しさを優先する。

また、`ViewPat` を `BracketedExpr(p)` で `p == 1` のときだけ許可する設計は、通常式の文法と干渉せず、既存の `Haskell.hpeg` の構造を最小限に保てる。

## 参考文献

- `tett23/emet` `docs/adr/0116-mimoid-peg-hs-haskell-syntax-and-pattern-guards.md`（提案中）
- `tett23/emet` `ADR 0111`: `docs/adr/0111-haskell-import-safe-sugar-and-cabal-config.md`
- `tett23/peg-hs`（`671b3a6e13bb5f19a1448b9944cf271add9ded14`）: `packages/peg-grammar/src/Peg/Grammar.hs`、`packages/peg-grammar/src/Peg/Grammar/Assemble.hs`、`packages/peg-grammar/src/Peg/Grammar/Types.hs`、`packages/peg-codegen/src/Peg/Codegen.hs`、`packages/peg-lsp/src/Peg/Lsp/Interpret.hs`
- GHC User's Guide — Pattern synonyms: https://downloads.haskell.org/ghc/latest/docs/users_guide/exts/pattern_synonyms.html
- GHC User's Guide — View patterns: https://downloads.haskell.org/ghc/latest/docs/users_guide/exts/view_patterns.html
- Haskell 2010 Language Report — Pattern Guards: https://www.haskell.org/onlinereport/haskell2010/haskellch3.html
