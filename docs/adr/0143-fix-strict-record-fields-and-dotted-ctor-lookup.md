# ADR 0143: レコード正格フィールド判定とドット付きモジュール構築子参照の修正

Status: proposed

## 文脈

Haskell のデータ構築子およびレコード構築子における正格性フラグ（`!`）は、構築時に該当フィールド式を弱頭部正規形（WHNF）まで評価することを定める。
これにより、不要なサンク確保（`LetThunk`）と後続の強制呼び出し（`_mimoid_force`）を避け、参照カウント操作（`__mimoid_dup` および `__mimoid_drop`）とサンクを介した参照循環を抑えられる。

しかし、`tett23/peg-hs`（`4ced2f077a70662ae7c5ee6ae9340bb416e0f51a`）のプロファイリングと調査の過程で、レコード型およびドットを含むモジュール名で定義された構築子の正格性フラグが完全に失われている二つの不具合が判明した。
具体的には、レコード構文の `FieldDecl` における `StrictMark` 検出が常に `false` になる不具合と、構築子生成処理 `build_con` がモジュール修飾付き構築子名を `split_once('.')` で先頭のドットから分割するため `prog.ctors` の検索に失敗する不具合である。

本 ADR（ベースコミット `ac93f1478d3e451d0bc2e55f62a0c1975c80196c`）は、これら二つの不具合の原因を確定し、既存の遅延意味論と [ADR 0124](0124-haskell-inline-pragma-and-strict-let.md)、[ADR 0125](0125-unboxed-tuples-sums-and-state-token-elimination.md)、および [ADR 0130](0130-force-unboxed-tuple-sum-scrutinees.md) の契約を保ちながら修正する設計を定める。

## 調査した事項

`tett23/mimoid`（`origin/main`、`ac93f1478d3e451d0bc2e55f62a0c1975c80196c`）および `tett23/peg-hs`（`4ced2f077a70662ae7c5ee6ae9340bb416e0f51a`）の実コードを確認した結果は次のとおりである。

### 1. `FieldDecl` と `ArgType` における `StrictMark` 判定の不具合

文法定義 `languages/haskell/grammar/Haskell.hpeg` において、レコードフィールド宣言と位置引数型は次の規則で定義される。

- `languages/haskell/grammar/Haskell.hpeg:125`: `FieldDecl <- VarId (Comma VarId)* Sym<'::'> StrictMark? TypeExpr(0)`
- `languages/haskell/grammar/Haskell.hpeg:215`: `ArgType <- StrictMark? TypeAtom`
- `languages/haskell/grammar/Haskell.hpeg:217`: `StrictMark <- Sym<'!'>`

したがって、`!` トークンは `FieldDecl` や `ArgType` の直接の子トークンではなく、子ルールノード `StrictMark` の内側に格納される。
一方、`languages/common/src/peghs.rs:1275-1277` の `CstNode::has_token` は直接の子トークンのみを走査する実装である。

それにもかかわらず、`languages/haskell/src/infer.rs` の `declare_data`（`3525` 行目、`3377` 行目で `DataDecl` または `NewtypeDecl` から取り出した宣言に対して `3431` 行目で呼ばれる）は次の判定を行っている。

- `languages/haskell/src/infer.rs:3563-3564`（`FieldDecl`）: `fd.has_token("!") || fd.collect_text().trim_start().starts_with('!')`
- `languages/haskell/src/infer.rs:3575-3576`（`ArgType`）: `at.has_token("!") || at.collect_text().trim_start().starts_with('!')`

この実装では、`fd.has_token("!")` と `at.has_token("!")` は常に `false` を返す。
`FieldDecl` の先頭テキストは `VarId` で始まり `!` で始まらないため、`fd.collect_text().trim_start().starts_with('!')` も常に `false` となり、レコード型の正格フィールドは例外なく `strict_fields = false` として登録される。
位置引数型 `ArgType` だけは先頭が `StrictMark?` であるため、`collect_text().trim_start().starts_with('!')` によって偶然機能している。

既存テスト `languages/haskell/tests/e2e.rs:611-625`（`adr0048_i1_strict_fields`）は `data Q = Q { qa :: !Int, qb :: !(Int) }` を定義しているが、`qb (Q 1 2)` のように非ボトム値だけを渡しているため、この不具合を検知できていなかった。

### 2. `build_con` における `split_once('.')` による `prog.ctors` 参照失敗

`languages/haskell/src/infer.rs:3205-3207` は、各モジュールの構築子を `(c.module.clone(), c.name.clone())` をキーとして `prog.ctors` に格納する。
`languages/haskell/src/lower.rs:1909` の `ctor` は、この構築子の IR 名を `format!("{module}.{name}")` として生成する。

しかし、`languages/haskell/src/lower.rs:1930-1934` の `build_con` は次のコードで `strict_fields` を取得している。

```rust
let strict_fields: Vec<bool> = name
    .split_once('.')
    .and_then(|(m, cn)| self.prog.ctors.get(&(m.to_owned(), cn.to_owned())))
    .map(|ci| ci.strict_fields.clone())
    .unwrap_or_default();
```

`module` にドットが含まれる場合（例: `Peg.Runtime.Position`）、`name` は `"Peg.Runtime.Position.Pos"` となる。
`name.split_once('.')` は先頭のドットで分割して `Some(("Peg", "Runtime.Position.Pos"))` を返すため、`self.prog.ctors.get(&("Peg", "Runtime.Position.Pos"))` は常に `None` となり、`strict_fields` は空ベクタ（全フィールド遅延）になる。

`languages/haskell/src/` 内で `prog.ctors` と `split_once('.')` の全参照箇所を `rg` で確認した結果、影響を受けるのは `lower.rs:1931` のみであった。

| 箇所 | 記述 | ドット付きモジュールでの影響 |
| --- | --- | --- |
| `languages/haskell/src/lower.rs:663` | `for ((m, c), ci) in &prog.ctors` | なし（タプルキーを直接走査） |
| `languages/haskell/src/lower.rs:1906` | `self.prog.ctors.get(&(module.to_owned(), name.to_owned()))` | なし（タプルキーを直接参照） |
| `languages/haskell/src/lower.rs:1931` | `name.split_once('.')` 後に `self.prog.ctors.get(...)` | あり（常に `None` になる） |
| `languages/haskell/src/lower.rs:3901` | `self.prog.ctors.get(&(self.module.to_owned(), c))` | なし（`self.module` をそのまま使用） |
| `languages/haskell/src/infer.rs:646` | `qual.rsplit_once('.')` | なし（既に `rsplit_once` を使用） |

### 3. 影響範囲（`mimoid` 標準ライブラリおよび `peg-hs`）

`mimoid` 同梱の `languages/haskell/lib/` を `rg` で走査したところ、ドット付きモジュールで正格フィールド（または組み込み `strict_fields: vec![true, ...]`）を持つヒープ構築子（`Ctor::Data`）は次のとおりである。

- `languages/haskell/lib/Data/Text/Unsafe.hs:7`: `data Iter = Iter !Char !Int`（位置引数型のため不具合 1 は回避していたが、ドット付きモジュールのため不具合 2 で `strict_fields` が失われていた）
- `languages/haskell/src/infer.rs:3140-3167`: `Data.ByteString.Internal.BS`。`strict_fields: vec![true, true]` で `inf.scope.ctors` に登録され、`infer.rs:3190-3197` と `3205-3207` を経由して `prog.ctors` に入るが、`lower.rs:1898-1903` の `Ctor::Identity` 対象外のため `Ctor::Data` として `build_con` を通り、不具合 2 で正格性が失われていた。

なお、`languages/haskell/lib/GHC/Exts.hs` の `I#` と `W#` も `infer.rs:3108` で `strict_fields: vec![true]` が設定されるが、`lower.rs:1898` で `Ctor::Identity` として早期リターンするため `build_con` の不具合 2 の影響は受けない。
また、`languages/haskell/lib/` 内の `data` 宣言には `:: !` を含むレコード正格フィールドは確認されなかった。

一方、`tett23/peg-hs` の `packages/peg-runtime/src/`（いずれもドット付きモジュール）では、次のレコード型が正格フィールド（`!`）と遅延フィールドを混在させており、不具合 1 と不具合 2 の双方の影響を直接受けている。

| モジュールと定義箇所 | 正格フィールド（`!`） | 遅延フィールド |
| --- | --- | --- |
| `Peg/Runtime/Position.hs:17-25` `Pos` | `posOffset`, `posLine`, `posColumn` | なし |
| `Peg/Runtime/Internal.hs:165-168` `Span` | `spanStart`, `spanEnd` | なし |
| `Peg/Runtime/Internal.hs:198-209` `ParseError` | `parseErrorPos`, `parseErrorExpected`, `parseErrorLabel`, `parseErrorMessage` | なし |
| `Peg/Runtime/Internal.hs:224-240` `SyntaxError` | `syntaxErrorLabel`, `syntaxErrorRange`, `syntaxErrorExpected`, `syntaxErrorMessage` | `syntaxErrorPos` |
| `Peg/Runtime/Internal.hs:301-322` `Config` | `cfgMemo`, `cfgDiscard`, `cfgDiscardAll`, `cfgCount`, `cfgTabstop`, `cfgRecover` | なし |
| `Peg/Runtime/Internal.hs:330-337` `Stats` | `statsEvaluations`, `statsMemoEntries`, `statsEntriesByRule` | なし |
| `Peg/Runtime/Internal.hs:380-400` `Ctx` | `ctxInput`, `ctxLen`, `ctxFail`, `ctxErrors`, `ctxDeps`, `ctxDepth`, `ctxLogs`, `ctxStats`, `ctxConfig`, `ctxWindow` | `ctxStore`, `ctxLines` |

加えて、`packages/peg-grammar/src/Peg/Grammar.hs:91-93,99`、`packages/peg-grammar/src/Peg/Grammar/Format.hs:284-286`、`packages/peg-grammar/src/Peg/Grammar/Incremental.hs:94,96`、`packages/peg-lsp/src/Peg/Lsp/Server.hs:118`、および `packages/peg-runtime/src/Peg/Runtime/Syntax.hs:135` の各レコードフィールドにも `!` が確認された。

なお、`/tmp/peg-hs-investigate-2026-12-19/` 配下の調査資産を確認したところ、`verify_fix/src_force/PegHsEntry.hs:16`（`posLine (syntaxErrorPos e)` を参照）および `noctx_9acdc6e_verify.log`（`parse 20KB` の `maxrss_bytes=437452800`、`n=1` など）が存在する。
本 ADR では、修正後の `instructions retired`、`ru_maxrss`、および `_mimoid_force` サンプル数の削減幅は未計測として扱い、受けいれ条件で実測して検証する。

## 実装すること

### 1. `infer.rs` における `StrictMark` 判定の修正

`languages/haskell/src/infer.rs:3563-3564`（`FieldDecl`）および `languages/haskell/src/infer.rs:3575-3576`（`ArgType`）を、テキスト先頭一致および `has_token("!")` から子ルールノードの有無による判定へ置き換える。

```rust
// FieldDecl (infer.rs:3563-3564)
let strict = fd.child_rule("StrictMark").is_some();

// ArgType (infer.rs:3575-3576)
let strict = at.child_rule("StrictMark").is_some();
```

この変更により、同一の `FieldDecl` で複数フィールドをまとめて宣言する場合（例: `a, b :: !Int`）も含め、`3567-3571` 行目のループで全フィールドに `strict = true` が正しく設定される。
`ArgType` 側も同じ `child_rule("StrictMark").is_some()` に統一することで、テキスト走査への依存を除く。

### 2. `lower.rs` における構築子キー分割の修正

`languages/haskell/src/lower.rs:1930-1934`（`build_con`）の `name.split_once('.')` を `name.rsplit_once('.')` に変更する。

```rust
let strict_fields: Vec<bool> = name
    .rsplit_once('.')
    .and_then(|(m, cn)| self.prog.ctors.get(&(m.to_owned(), cn.to_owned())))
    .map(|ci| ci.strict_fields.clone())
    .unwrap_or_default();
```

Haskell の構築子識別子 `ConId`（`languages/haskell/grammar/Haskell.hpeg:374`、`&CapRaw IdentTok Sp`）はドットを含まないため、`format!("{module}.{name}")` の最後のドットで分割すれば、モジュール名にいくつドットが含まれていても `(module, ctor_name)` が一意に復元される。
また、`_TupleN`、`_Nil`、`_Cons` のようなドットを含まない組み込み IR 名では `rsplit_once('.')` が `None` を返すため、`strict_fields` は空（全フィールド遅延）のままとなる。

### 3. 既存設計との整合

`build_con`（`languages/haskell/src/lower.rs:1940-1944`）は既に `strict_fields.get(i).copied().unwrap_or(false)` が `true` なら `delay_strict`（`lower.rs:1763-1776`）、`false` なら `delay`（`lower.rs:1738-1760`）を呼ぶ構造になっている。
そのため、既存の lowering 規約を変更する必要はない。

- **[ADR 0124](0124-haskell-inline-pragma-and-strict-let.md) との整合**: `delay_strict` は非変数アトミック式をそのまま返し、それ以外を `Let { strict: true, pure: false, value: force(e) }` に束縛する。これは [ADR 0124](0124-haskell-inline-pragma-and-strict-let.md) の正格 `let` 表現と完全に一致する。
- **[ADR 0125](0125-unboxed-tuples-sums-and-state-token-elimination.md) および [ADR 0130](0130-force-unboxed-tuple-sum-scrutinees.md) との整合**: `build_unboxed_con`（`lower.rs:1952`）は `build_con` と独立しているため、非ボックスタプルと非ボックス和の扱いには影響しない。また、`ctor_apply`（`2006` 行目）、`ctor_fn`（`2025` 行目）、レコード構築（`2856` 行目）、および `pat_to_expr`（`3939` 行目）などのすべての `build_con` 呼び出し箇所が一貫して正しい `strict_fields` を得る。

## 実装しないこと

- `languages/haskell/src/lower.rs` の `Ctor::Data` 自体に `strict_fields` を複製して保持するリファクタリングは行わない（`rsplit_once('.')` の 1 行変更で全呼び出し箇所が `prog.ctors` の単一情報源を参照できるため）。
- 正格フィールドではないフィールドを自動的に正格化する推測最適化は行わない（`SyntaxError.syntaxErrorPos` や `Ctx.ctxLines` の遅延意味論を壊さないため）。
- `delay_strict` が `E::Var` を一律に `force` する既存挙動の変更は行わない（必要であれば別 ADR で正格性解析と併せて検討する）。
- `Data.Text.Internal.Text` のように現状 `!` が付されていない `languages/haskell/lib/` の型定義の変更は行わない。

## 不変条件

- `I1`: レコード構文（`FieldDecl`）および位置引数構文（`ArgType`）の双方において、`!` が付いたフィールドのみ `CtorInfo.strict_fields[i]` が `true` となり、`!` がないフィールドは `false` となる。
- `I2`: モジュール名に 0 個以上のドットを含む場合（例: `Main`、`A.B`、`Peg.Runtime.Position`）のいずれでも、`build_con` は `prog.ctors` から該当構築子の `strict_fields` を取得し、`strict_fields[i] == true` のフィールドに `delay_strict` を、`false` のフィールドに `delay` を適用する。
- `I3`: 非正格フィールド（`!` なし）には `error` や未定義値を渡しても、そのフィールドを実際に強制するまでは評価されない（遅延意味論が維持される）。
- `I4`: `build_unboxed_con` およびドットを含まない組み込み構築子（`_TupleN`、`_Nil`、`_Cons`、`Ctor::Identity`）の挙動と正格性は本修正によって変化しない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| ドットなしモジュール（`Main`）の `data R = R { a :: !Int, b :: Int }` に対し `b (R (error "boom") 1)` を評価 | `error "boom"` が発生し異常終了する | I1, I2 |
| ドットなしモジュール（`Main`）の `data R = R { a :: !Int, b :: Int }` に対し `a (R 1 (error "boom"))` を評価 | `1` を出力し正常終了する | I1, I3 |
| 複数フィールド一括宣言 `data M = M { x, y :: !Int, z :: Int }` に対し `z (M 1 (error "y") (error "z"))` を評価 | `error "y"` が発生する | I1, I2 |
| 多階層ドット付きモジュール（`A.B.C`）の `data P = P { p1 :: !Int, p2 :: Int }` に対し `p2 (P (error "p1") 2)` を評価 | `error "p1"` が発生する | I1, I2 |
| 多階層ドット付きモジュール（`A.B.C`）の `data P = P { p1 :: !Int, p2 :: Int }` に対し `p1 (P 3 (error "p2"))` を評価 | `3` を出力し正常終了する | I1, I3 |
| ドット付きモジュールの部分適用構築子（`let mk = P in p2 (mk (error "p1") 2)`）を評価 | `ctor_fn` 経由で `build_con` が呼ばれ `error "p1"` が発生する | I1, I2 |
| ドット付きモジュールの位置引数型 `data Iter = Iter !Char !Int` に対し `Iter (error "c") 0` を構築 | `error "c"` が発生する | I1, I2 |
| `posOffset`, `posLine`, `posColumn` を正格に持つ `Pos` を遅延フィールド `syntaxErrorPos` に格納する構成で `posLine` のみ参照するテストと `posColumn` を参照するテスト | `syntaxErrorPos` 自体は構築時に強制されず、参照時に `Pos` の全正格フィールドが WHNF で構築される | I1, I2, I3 |
| `(# undefined, 42 #)` や `(undefined, 42)` を構築して第 2 要素のみ参照 | `undefined` は評価されず `42` を返す | I4 |

## 受けいれ条件

- `A1`: `languages/haskell/src/infer.rs:3563-3564` と `3575-3576` が `child_rule("StrictMark").is_some()` を使用し、`languages/haskell/src/lower.rs:1931` が `rsplit_once('.')` を使用する。
- `A2`: `I1` から `I4` を検証する自動テスト（`dotfiles ADR 0124` 準拠の `adr0143_i1_...` 名）がすべて通過し、`languages/haskell` の `cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、および既存テスト（`adr0048_i1_strict_fields` を含む）が通過する。
- `A3`: `tett23/peg-hs`（`4ced2f0`）と `Emet` 1,256 件のパリティ検査が修正前と同じ結果で全件通過する。
- `A4`: `Emet` ベンチマーク（`parse 20KB` 等）で修正前後を比較し、`instructions retired`、`ru_maxrss`、および `_mimoid_force` のサンプル数を新しいベンチマーク記録（`docs/benchmarks/`）または PR 本文に残す。

## テスト設計

テスト名は `dotfiles ADR 0124` に従って先頭に `adr0143_i<番号>_` または `adr0143_a<番号>_` を付ける。
新規テストは `languages/haskell/tests/adr0143.rs` に配置する。

1. `adr0143_i1_i2_record_strict_field_forces_on_construction`: ドットなしモジュールで `data R = R { a :: !Int, b :: Int }` と複数フィールド宣言 `data M = M { x, y :: !Int, z :: Int }` を構築し、`a` / `x` / `y` に `error` を渡したときに構築時に失敗することを確かめる。
2. `adr0143_i1_i3_record_non_strict_field_stays_lazy`: 上記と同じ型で非正格フィールド `b` / `z` に `error` を渡しても正格フィールド参照が正常終了することを確かめる。
3. `adr0143_i1_i2_dotted_module_record_strict_field_forces`: `A.B.C` のように複数ドットを含むモジュールでレコード構築子および部分適用（`ctor_fn` 経由）を評価し、正格フィールドが強制されることを確かめる。
4. `adr0143_i1_i3_dotted_module_record_lazy_field_stays_lazy`: `A.B.C` のレコード型の非正格フィールドに `error` を渡しても参照されない限り失敗しないことを確かめる。
5. `adr0143_i1_i2_dotted_module_positional_strict_ctor`: `Data.Text.Unsafe.Iter` と同形のドット付きモジュール位置引数型で正格フィールドが強制されることを確かめる。
6. `adr0143_i1_i2_i3_pos_and_syntax_error_laziness`: `peg-hs` の `Pos`（全フィールド `!Int`）と `SyntaxError`（`syntaxErrorPos` のみ非正格）を模したドット付きモジュール型において、`syntaxErrorPos` に `error` を渡して構築しても参照しなければ成功すること、`posLine (syntaxErrorPos se)` を評価した際に `Pos` が構築されて `posColumn` に渡した `error` も同時に強制されること、および非ボトムの `Pos` で `posColumn` を参照した際に正常な値が返ることを確かめる（新規テスト）。
7. `adr0143_i4_tuple_and_unboxed_tuple_remain_lazy`: タプルと非ボックスタプルの遅延フィールドに `undefined` を渡して第 2 要素だけを参照し、正常終了することを確かめる。
8. 手動確認（`A3`、`A4`）: `Emet` の 1,256 件パリティ検査を実行して回帰がないことを確認し、`parse 20KB` 等のベンチマークで `instructions retired`、`ru_maxrss`、および `_mimoid_force` のサンプル数を修正前と対比する。

## トレードオフ

### 利点

- 修正箇所は `infer.rs` の 2 行と `lower.rs` の 1 行にとどまり、最小差分で Haskell 2010 の `!` 正格意味論を回復できる。
- `peg-hs` の `Pos`、`Span`、`Config`、`Stats`、`Ctx`、`SyntaxError` の正格フィールド、および `Data.Text.Unsafe.Iter`、`Data.ByteString.Internal.BS` で不要な `LetThunk` 確保と `_mimoid_force` 呼び出しが減り、実行時間、メモリ使用量、参照カウント負荷、およびサンク経由の参照循環の改善が見込める（実測値は `A4` で確認する）。

### リスクと緩和策

- これまで不具合 1 および 2 によって偶発的に遅延評価されていた既存コード（とくに `Data.ByteString.Internal.BS` や `peg-hs` 内のレコード型）が、修正後に未評価のボトム値や自己参照ノットを正格評価してクラッシュする可能性がある。ただし、GHC および Haskell 2010 準拠のコードでは `!` フィールドは常に構築時に WHNF 評価されるため、このリスクは `A2` と `A3`（`Emet` 1,256 件パリティ検査）で早期検出できる。
- `delay_strict` は `E::Var` に対しても `force` を発行するため、既に WHNF と分かっている変数が構築子へ渡される経路で冗長な強制呼び出しが増える可能性がある。これは `A4` のベンチマークで `_mimoid_force` サンプル数を計測して検証し、必要なら後続 ADR で WHNF であることが既知の値の伝播を扱う。

## 参考文献

- [ADR 0048](0048-haskell-syntax-for-peg-hs-generated-parsers.md)
- [ADR 0124](0124-haskell-inline-pragma-and-strict-let.md)
- [ADR 0125](0125-unboxed-tuples-sums-and-state-token-elimination.md)
- [ADR 0130](0130-force-unboxed-tuple-sum-scrutinees.md)
- `dotfiles ADR 0124`（不変条件と受けいれ条件およびテスト名の規則）
- `tett23/mimoid` コミット `ac93f1478d3e451d0bc2e55f62a0c1975c80196c`（ベース `origin/main`）
- `tett23/peg-hs` コミット `4ced2f077a70662ae7c5ee6ae9340bb416e0f51a`
