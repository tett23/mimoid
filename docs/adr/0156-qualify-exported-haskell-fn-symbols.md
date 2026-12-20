# ADR 0156: 公開 Haskell トップレベル関数シンボルのモジュール修飾と `apply_exports` の解決整合

Status: accepted-pending

## 文脈

`tett23/emet` の `tett23/emet ADR 0118`（`peg-hs` コアパッケージの E2E 統合）では、`tett23/emet` `.worktrees/impl-adr-0118`（`af809412a160cc7427f40b41274610e73b0d3429`、`CombinedHaskellProgram` による未コミット変更を含む）と `tett23/mimoid` `66476f65f6cb443a185c2b7211dcc1b29bec4eba`、および `tett23/peg-hs` `758ba17ac10421e1ed44ac19466b00e566a635e8` を組み合わせて検証した。
この構成は、[ADR 0155](0155-macho-data-segment-align-and-large-module-stack.md) により既定の `8 MiB` スレッドスタック（`ulimit -s` の変更なし）で `aarch64-apple-darwin`（`14 MiB` 実行形式、`dyld` エラーなし）および `wasm32-wasip1`（`7.5 MiB`、`hs_init`、`libHSrts`、`libc.so`、および `libc.dylib` を含まない）のビルドを通過した。
実行検証でも、`parseGrammar`（正常入力および空入力）、`check`、`generateFromSource`（実 `peg-hs gen` と `4,271` 文字でバイト一致）、`Peg.Lsp.Rpc.maxContentLength`（ネイティブおよび `wasm32-wasip1` で `33504271`）、`Peg.Lsp.Interpret.interpreted`（既定 `wasmtime` スタックで `1`、終了コード `0`）、`Peg.Codegen.Rust.generateRustFromSource`（1 ルール文法で `58349`、終了コード `0`）、および生成パーサ `CalcSample.hs` と `peg-runtime`（ネイティブおよび `wasm32-wasip1` で `63`、終了コード `0`）が通過している。

しかし、複数モジュールを単一の `FrontendCoreModule` へ降下する経路で、異なるモジュールが同名の公開トップレベル関数を定義するとシンボル衝突が起きる問題が `tett23/emet ADR 0118` の最後のブロッカーとして残っている。
具体的には、`Peg.Runtime.Json.renderJson` と `Peg.Lsp.Json.renderJson` が双方とも非修飾の `renderJson` へ降下し、Emet 側の結合プレフィックス付与後に双方が `__hs_combined__renderJson` となって `Peg.Lsp.Json.renderJson` が `Peg.Runtime.Json.renderJson` で上書きされる。
その結果、`Peg.Lsp.Json.renderJson` の呼び出しが `wasm32-wasip1` で `wasm trap: wasm unreachable instruction executed`（終了コード `134`）、`aarch64-apple-darwin` で終了コード `1` により失敗した。

そこで本 ADR（ベースコミット `66476f65f6cb443a185c2b7211dcc1b29bec4eba`）は、ユーザーモジュールの公開トップレベル値（関数、パターン束縛、双方向パターンシノニム構築子、およびレコードフィールドセレクタ）の内部コアシンボルを常にモジュール名で修飾する方針と、それに合わせた `apply_exports` および既存テストの整合方法を定める。

## 調査した事項

`tett23/mimoid` `66476f65f6cb443a185c2b7211dcc1b29bec4eba` の `languages/haskell/src/` と `tett23/peg-hs` `758ba17ac10421e1ed44ac19466b00e566a635e8`、および `tett23/emet` `.worktrees/impl-adr-0118` の `src/haskell_import.rs` を確認した事項は次のとおりである。

### 1. `fn_symbol` と `top_sym` における非修飾シンボルの生成

`languages/haskell/src/infer.rs:3016-3022` の `fn_symbol` は、次の条件でモジュール修飾を切り替えている。

```rust
pub fn fn_symbol(m: &ModSrc, raw: &str, exported: bool) -> String {
    if raw == "main" || !exported || m.is_lib {
        crate::lower::clean_hs_sym(&format!("{}__{raw}", m.sym))
    } else {
        crate::lower::clean_hs_sym(raw)
    }
}
```

さらに、`languages/haskell/src/lower.rs:1675-1682` の `Lw::top_sym` は、`fn_symbol` を呼び出さずに同じ分岐を重複実装している。
これらがユーザーモジュール（`m.is_lib == false`）の公開定義（`exported == true` かつ `raw != "main"`）を非修飾の `clean_hs_sym(raw)` へ落とすため、同一コンパイル空間に複数のユーザーモジュールが同名の公開定義を持つと `FrontendCoreModule.funcs` 内で名前が衝突する。

`fn_symbol` の呼び出し箇所は `infer.rs` の 4 箇所であり、`top_sym` の呼び出し箇所は `lower.rs` の 6 箇所である。

- `infer.rs:3484`: トップレベル関数定義（`g.funs`）
- `infer.rs:3504`: トップレベルパターン束縛（`g.pats`）
- `infer.rs:3742`: 双方向 `PatSynInfo` の `builder_sym`
- `infer.rs:4134`: レコードフィールドセレクタ
- `lower.rs:3823`: `strict_params` および `unlifted_ret_funcs` の収集（`g.funs`）
- `lower.rs:3864`: トップレベル関数定義の降下（`g.funs`）
- `lower.rs:3878`: トップレベルパターン束縛の降下（`g.pats`）
- `lower.rs:3908`: エントリモジュールの `main` 解決（`_hs_main`）
- `lower.rs:3954`: `data` および `newtype` のレコードフィールドセレクタ
- `lower.rs:4130`: レコードパターンシノニムのフィールドセレクタ

一方、それ以外の内部生成シンボルはすでにモジュール修飾されている。
確認した範囲では、クラスのデフォルトメソッド（`infer.rs:218` の `{module_sym}__dm_{class}_{method}`）、インスタンス定義（`infer.rs:4076` の `{m.sym}__inst_{class}_{head_name}`）、インスタンスメソッド（`infer.rs:222` の `{inst_sym}__{method}`）、パターンシノニムの matcher（`infer.rs:3740` の `{self.module_sym}__ps_match_{name}`）、およびリフト済みラムダ（`lower.rs:1625` の `{self.msym}__lam{counter}`）がいずれもモジュール接頭辞を持つ。

### 2. `HaskellInterface` と `tett23/emet` 側のシンボル解決

`languages/haskell/src/program.rs:972-1024` の `build_haskell_interface` は、`HaskellExportSig`（`program.rs:984-989`）において公開名 `name` と降下後のコアシンボル `core_symbol: sym`（`ValKind::Fn` が保持する `fn_symbol` の返り値）を別フィールドとして返している。
同様に、`tett23/emet` `.worktrees/impl-adr-0118` の `src/haskell_import.rs:2728-2779` は、Emet 側へ公開する名前として `exp.name` を使い、降下済みコア関数への参照として `exp.core_symbol`（`meta.defined_in_hs` に含まれる場合は `format!("{prefix}{}", exp.core_symbol)`）を使っている。
そのため、`fn_symbol` と `top_sym` が常に `<mod_sym>__<raw>` を返すよう変更しても、`tett23/emet` の `src/haskell_import.rs` は `HaskellInterface.exports` 経由で修飾済みコアシンボルをそのまま解決できる。

### 3. `apply_exports` と既存テストが前提とするエクスポート名

`languages/haskell/src/lower.rs:540-644` の `apply_exports` には、今回の修飾変更で影響を受ける 2 箇所の前提がある。
第 1 に、`exports.is_empty()` 経路（`lower.rs:541-549`）で収集した `target_names`（すなわち `FrontendFunc.name`）を、569 行目から 573 行目で `iface.values.get(exp)` のキーとして引いている。
`FrontendFunc.name` が `Mod__foo` へ変わると、`iface.values` のキー（非修飾名 `foo`）と一致しなくなり、型シグネチャ取得が `None` に落ちて `force_return` とイータ展開がスキップされる。

第 2 に、`!exports.is_empty()` 経路（`lower.rs:550-557`）では、呼び出し元が非修飾の関数名を指定し、生成された公開 `FrontendFunc.name` も同じ非修飾名であることを前提としている。
確認した既存呼び出しは次のとおりである。

- `languages/haskell/tests/adr0120.rs:149-166`: `mimoid-hs --export peghs_parse_cbor_cst` を呼び出し、`pub_funcs[0].name == "peghs_parse_cbor_cst"` を検査する。
- `languages/haskell/tests/adr0129.rs:105-106,174-175,258-259`: `compile_program_with_exports` に `"evalBoth"`、`"bytesSumEntry"`、`"parseLikeEntry"` を渡す。
- `languages/haskell/tests/adr0131.rs:103-105,117,198,209,294,306`: `compile_program_with_exports` に `"lazyNonPointfree"`、`"pairEntry"`、`"parseLikeEntry"` を渡し、C 側で同名のシンボルを呼ぶ。
- `languages/haskell/tests/adr0146.rs:511-523`: `compile_program_with_exports` に `"runLeakCheck"` を渡し、C 側で `runLeakCheck` を呼ぶ。

これに加え、`exports.is_empty()` のまま非修飾シンボル名を直接参照する既存テストが 2 ファイルある。
`languages/haskell/tests/adr0131.rs:150-161` は `compile_program_with_exports(&[main_hs], &[])` の出力から C シンボル `lazyWithEmptyExports` を呼び出す。
また、`languages/haskell/tests/adr0126.rs:133-141,172-174` は `compile_source` の出力から `"tEmpty"`、`"tAscii"`、`"tAsciiAgain"`、`"tUnicode"`、および `"tEmoji"` を `find_func` で検索する。
一方、`tests/adr0125.rs:147`、`tests/adr0130.rs:202`、および `tests/adr0146.rs:341` はすでに `Main__` 接頭辞付きの名前を許容している。

### 4. `peg-hs` `758ba17` コアパッケージにおける実衝突の調査

`tett23/peg-hs` `758ba17ac10421e1ed44ac19466b00e566a635e8` の `packages/peg-runtime/src`、`packages/peg-grammar/src`、`packages/peg-codegen/src`、および `packages/peg-lsp/src/Peg/Lsp/{Interpret,Json,JsonParser,Rpc}.hs`（計 38 ファイル）を走査し、複数のモジュールがそれぞれ定義して公開している同名の小文字トップレベル値を確認した。

- `renderJson`: `Peg.Runtime.Json`（`packages/peg-runtime/src/Peg/Runtime/Json.hs:65-66`）および `Peg.Lsp.Json`（`packages/peg-lsp/src/Peg/Lsp/Json.hs:69-70`）で重複定義および公開される。
- `parse`: `Peg.Grammar.SelfHosted`（`packages/peg-grammar/src/Peg/Grammar/SelfHosted.hs:22-27`）、`Peg.Grammar.SelfHostedSyntax`（`packages/peg-grammar/src/Peg/Grammar/SelfHostedSyntax.hs:256-261`）、および `Peg.Lsp.JsonParser`（`packages/peg-lsp/src/Peg/Lsp/JsonParser.hs:44-49`）で重複定義および公開される。
- `parseRecover`: `Peg.Grammar.SelfHosted`（`packages/peg-grammar/src/Peg/Grammar/SelfHosted.hs:32-37`）および `Peg.Grammar.SelfHostedSyntax`（`packages/peg-grammar/src/Peg/Grammar/SelfHostedSyntax.hs:271-276`）で重複定義および公開される。

これに対し、公開リスト上では重複して現れる `countedItems`（`packages/peg-grammar/src/Peg/Grammar/Types.hs:91-92`）、`labeledNode`、`labeledToken`、および `labeledTokens`（`packages/peg-runtime/src/Peg/Runtime/Syntax.hs:303-304,311-312,315-316`）は、いずれも単一モジュールでのみ定義され、他モジュールからは再エクスポートされていることを確認した。
したがって、実コードの重複定義は上記 3 名前である。

### 5. `tett23/emet ADR 0118` で観測した副次事項

`tett23/emet ADR 0118` の検証では、`wasmtime` の既定呼び出しスタック上で深いサンク強制連鎖が `call stack exhausted` に達する事象も観測された。
具体的には、`generateFromSource` は `max-wasm-stack=16777216`（`16 MiB`）、`generateRustFromSource` は `max-wasm-stack=67108864`（`64 MiB`）で終了コード `0` となった一方、ネイティブ（`aarch64-apple-darwin`）は既定 `8 MiB` スタックで通過した。
この事象はシンボル衝突とは独立した実行時スタック特性であり、本 ADR の変更対象とはしない。

## 実装すること

### 1. `fn_symbol` と `Lw::top_sym` の常時モジュール修飾と共通化

`languages/haskell/src/infer.rs:3016-3022` の `fn_symbol` を、条件分岐なしで常にモジュール修飾済みシンボルを返す実装へ変更する。

```rust
/// The symbol of a top-level value, as the lowering names it.
pub fn fn_symbol(m: &ModSrc, raw: &str, _exported: bool) -> String {
    qualify_fn_symbol(&m.sym, raw)
}

pub(crate) fn qualify_fn_symbol(mod_sym: &str, raw: &str) -> String {
    crate::lower::clean_hs_sym(&format!("{mod_sym}__{raw}"))
}
```

あわせて、`languages/haskell/src/lower.rs:1675-1682` の `Lw::top_sym` を `crate::infer::qualify_fn_symbol(&self.msym, raw)` へ委譲し、型推論側と降下側の命名規則が再び乖離しないようにする。
`fn_symbol` の引数 `_exported` の削除やシグネチャ変更は、今回の差分を最小限に保つため行わない。
これにより、トップレベル関数、パターン束縛、双方向パターンシノニム構築子、`data` および `newtype` のレコードフィールドセレクタ、ならびにレコードパターンシノニムのフィールドセレクタのすべてが `<mod_sym>__<raw>` に統一される。

### 2. `apply_exports` における型シグネチャ検索と明示エクスポート解決

`languages/haskell/src/lower.rs:295` および `540-644` の `apply_exports` を拡張し、`lower_program_with_exports`（`lower.rs:184-188`）からエントリモジュール名 `entry_name: Option<&str>`（`mods.iter().find(|m| m.is_entry).map(|m| m.name)`）を受け取る。
`exports.is_empty()` 経路では、従来どおり `core.funcs` の公開関数（`f.is_pub && f.name != "main" && f.name != "mimoid_entry"`）を `target_names` として集め、型シグネチャ検索を `iface.values.values().find_map(|vi| matches!(&vi.kind, ValKind::Fn { sym, .. } if sym == exp).then_some(&vi.scheme.ty))` へ改める。
これにより、関数名が `Mod__foo` に修飾されても、`ValKind::Fn.sym` との完全一致で必ず正しいモジュールの型シグネチャを取得し、`force_return` およびイータ展開を適用できる。

一方、`!exports.is_empty()` 経路では、指定された各 `exp` について、次の優先順位で内部関数シンボル `internal_sym` と型シグネチャ `ty` を解決する。

1. `core.funcs` に `f.name == *exp` が存在する場合は、`internal_sym = exp` を選び、`ValKind::Fn { sym, .. }` が `exp` と一致する `vi.scheme.ty` を取得する。
2. 存在しない場合、`entry_name` の `ModIface` に `iface.values.get(exp)` かつ `ValKind::Fn { sym, .. }` があれば、その `sym` と `&vi.scheme.ty` を選ぶ。
3. それでも存在しない場合、すべての `prog.ifaces.values()` から `iface.values.get(exp)` かつ `ValKind::Fn { sym, .. }` を収集する。一意な `sym` が 1 件だけあればそれを採用し、0 件なら `exported symbol '{exp}' not found`、2 件以上なら `ambiguous exported symbol '{exp}'`（候補シンボルを昇順列挙）のエラーを返す。

解決後、`internal_sym == *exp` の場合は従来どおり `internal_sym` を `{exp}__inner` へ改名して内部参照を置換し、公開ラッパ `exp` を生成する。
`internal_sym != *exp` の場合は、`internal_sym` を改名せず `is_pub = false`（638 行目から 642 行目のループで設定）のまま残し、`internal_sym` を呼び出す公開ラッパ `exp` を生成する。
`orig_arity >= type_arity` の場合に `param_types` を `core.funcs[idx]` へ反映する処理（600 行目から 604 行目）は、双方の経路で維持する。
これにより、既存の `compile_program_with_exports` および `mimoid-hs --export` の非修飾名 ABI（[ADR 0120](0120-peghs-0136-parser-compilation.md)、[ADR 0129](0129-reclaim-runst-and-closure-heap-in-mcor.md)、[ADR 0131](0131-auto-force-ffi-return-and-reclaim-remaining-parser-heap.md)、および [ADR 0146](0146-perceus-ownership-unification-reuse-and-remove-hcon.md)）を維持しながら、明示指定のない内部コアシンボルからの非修飾名漏洩をなくす。

### 3. 既存テスト 2 ファイルのシンボル名更新

`exports.is_empty()` 経路で非修飾名を直接参照していた次の 2 ファイルを、モジュール修飾済みのシンボル名へ更新する。

- `languages/haskell/tests/adr0126.rs:133-141,172-174`: `"tEmpty"`、`"tAscii"`、`"tAsciiAgain"`、`"tUnicode"`、および `"tEmoji"` を `"Main__tEmpty"`、`"Main__tAscii"`、`"Main__tAsciiAgain"`、`"Main__tUnicode"`、および `"Main__tEmoji"` へ更新する。
- `languages/haskell/tests/adr0131.rs:158,161`: `lazyWithEmptyExports` を `Main__lazyWithEmptyExports` へ更新する。

## 実装しないこと

- `HaskellInterface`、`HaskellExportSig`、および `HaskellCompileOutput` の公開型シグネチャは変更しない。
- `exports.is_empty()` のときにエントリモジュールの公開関数に対して非修飾名のエイリアスラッパを自動生成する処理は実装しない（複数モジュール結合時に非修飾名が外部シンボルと衝突する余地を残さないため）。
- `tett23/emet` 側の `src/haskell_import.rs` の改修は本 ADR の範囲外とし、`tett23/emet` の追従 ADR で扱う。
- `wasmtime` の既定スタックサイズにおける `call stack exhausted`（`generateFromSource` および `generateRustFromSource`）への最適化やトランポリン化は、本 ADR の範囲外とする。
- `fn_symbol` の未使用引数 `_exported` の削除による公開 API の破壊的変更は行わない。

## 型とデータ構造

公開型への追加や変更はない。
内部ヘルパのシグネチャ変更は次のとおりである。

```rust
// languages/haskell/src/infer.rs
pub(crate) fn qualify_fn_symbol(mod_sym: &str, raw: &str) -> String;
pub fn fn_symbol(m: &ModSrc, raw: &str, _exported: bool) -> String;

// languages/haskell/src/lower.rs
fn apply_exports(
    core: &mut FrontendCoreModule,
    prog: &Program,
    entry_name: Option<&str>,
    exports: &[String],
) -> R<()>;
```

## 不変条件

- I1: `is_lib` の真偽、公開可否、および関数名（`main` を含む）にかかわらず、`fn_symbol` と `Lw::top_sym` は常に `clean_hs_sym(&format!("{mod_sym}__{raw}"))` と等しい。
- I2: 異なるモジュール名を持つ 2 つ以上のユーザーモジュールが同名の公開トップレベル関数（`renderJson` や `parse` 等）やレコードフィールドセレクタ、あるいは双方向パターンシノニム構築子を定義しても、`FrontendCoreModule.funcs` 内の内部定義シンボルは衝突せず、各モジュールの呼び出しが自身の定義へ解決される。
- I3: `exports.is_empty()` のとき、`apply_exports` は修飾済みシンボル名（`<mod_sym>__<raw>`）から `ValKind::Fn.sym` 一致で正しいモジュールの型シグネチャを引き当て、公開ラッパに対して戻り値の強制とイータ展開を適用する。
- I4: `!exports.is_empty()` のとき、`apply_exports` は明示指定された非修飾名をエントリモジュール優先、次いで全モジュール中一意の順で解決して公開ラッパ `exp` を生成し、該当なしまたはエントリモジュール以外で 2 モジュール以上にまたがる曖昧な名前はエラーを返す。
- I5: `!exports.is_empty()` かつ `exp` が非修飾名として解決された場合でも、元モジュールの修飾済み関数シンボルは改名されず `is_pub = false` で維持され、他モジュールの同名関数と衝突しない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 単一モジュール `Main` が `foo` を公開し `exports = []` でコンパイル | コア関数名は `Main__foo` となり、`apply_exports` が `Main.foo` の型シグネチャでラッパを生成する | I1, I3 |
| 単一モジュール `Main` が `foo` を公開し `exports = ["foo"]` でコンパイル | 公開関数 `foo` が `Main__foo`（`is_pub = false`）を呼び出し、`foo` 以外の公開関数は存在しない | I4, I5 |
| `ModA` と `ModB` がともに `renderJson`（異なる型および戻り値）を公開し、`Main` が双方を修飾インポートして `exports = []` でコンパイル | `ModA__renderJson` と `ModB__renderJson` が別々に存在し、`Main` から呼んだ結果がそれぞれの実装値と一致する | I1, I2, I3 |
| `ModA` と `ModB` がともに `parse` を公開し、エントリでない `exports = ["parse"]` を指定 | 曖昧エラー（`ambiguous exported symbol 'parse'`）を返す | I4 |
| `Main`（エントリ）と `ModB` がともに `parse` を公開し、`exports = ["parse"]` を指定 | エントリモジュール `Main__parse` を優先して公開ラッパ `parse` を生成し、`ModB__parse` は `is_pub = false` で保持される | I4, I5 |
| どのモジュールにも存在しない `exports = ["missing"]` を指定 | エラー（`exported symbol 'missing' not found`）を返す | I4 |
| `ModA` と `ModB` が同名のレコードフィールドセレクタまたは双方向 `PatSyn` 構築子を公開 | `ModA__<name>` と `ModB__<name>` が別々に生成され、衝突しない | I1, I2 |

## 受けいれ条件

- A1: `cargo test -p mimoid-hs` の全テスト（更新後の `tests/adr0126.rs` および `tests/adr0131.rs`、ならびに新規 `tests/adr0156.rs` を含む）が通過する。
- A2: `ModA.renderJson` と `ModB.renderJson` のような異なる型および実装を持つ同名公開関数を含む複数モジュール Haskell プログラムが、ネイティブおよび `wasm32-wasip1` の双方で互いに上書きせず正しい値を返す。
- A3: `mimoid-hs --export peghs_parse_cbor_cst`（`tests/adr0120.rs`）および既存の `compile_program_with_exports` テスト群（`tests/adr0129.rs`、`tests/adr0131.rs`、`tests/adr0146.rs`）が引き続き通過する。
- A4: `tett23/emet` が本 ADR の実装コミットへ追従した後に、`tett23/emet ADR 0118` の 4 パッケージ結合ビルドにおいて `Peg.Runtime.Json.renderJson` と `Peg.Lsp.Json.renderJson` の衝突が解消される。

## テスト設計

`languages/haskell/tests/adr0156.rs` を新規追加し、次のテストケースを実装する。

- `adr0156_i1_exported_fn_symbols_are_qualified`: 公開関数、非公開関数、パターン束縛、双方向パターンシノニム構築子、およびレコードフィールドセレクタを含む単一モジュールをコンパイルし、`FrontendCoreModule.funcs` と `HaskellInterface.exports` のコアシンボルがすべて `Main__<raw>` であることを検証する。
- `adr0156_i2_a2_same_name_exports_do_not_collide`: `ModA` と `ModB` が異なる型と実装の `renderJson` と `parse` を公開し、`Main` が双方を修飾インポートして呼び出すプログラムを `aarch64-apple-darwin`（またはホストネイティブ）と `wasm32-wasip1` で実行し、両モジュールの値が混線せずに返ることと、`core.funcs` に `ModA__renderJson` と `ModB__renderJson` が共存することを検証する。
- `adr0156_i3_empty_exports_applies_signature_wrapper`: `exports = []` で複数モジュールの同名遅延公開関数をコンパイルし、`apply_exports` が各モジュールの型シグネチャを `ValKind::Fn.sym` で正しく引いて戻り値を強制することを検証する。
- `adr0156_i4_i5_a3_explicit_exports_resolution`: 非修飾名での明示エクスポート（単一一致、エントリ優先、`ModB__parse` 非公開維持）、2 モジュール間の曖昧名拒否、および未定義名拒否をそれぞれ検証する。

さらに、既存の `languages/haskell/tests/adr0126.rs` と `languages/haskell/tests/adr0131.rs` を更新する。
あわせて、`adr0156_i4_i5_a3` 相当の既存互換として `tests/adr0120.rs`、`tests/adr0129.rs`、`tests/adr0131.rs`、および `tests/adr0146.rs` が変更なしで通過することを確認する。

## トレードオフ

`is_lib == false` でも非修飾シンボルを維持し、衝突が起きたときだけ修飾する案も考えられる。
しかし、その案では単一モジュールコンパイル時と複数モジュールコンパイル時でシンボル名が変化し、後から同名の公開関数を持つ別モジュールを追加したときに呼び出し側の仮定や外部シンボルの意味が壊れる。
本 ADR の常時モジュール修飾は、`HaskellInterface.exports` がすでに `name` と `core_symbol` を分離している設計と一致し、クラスメソッドやラムダなど既存のモジュール修飾規約とも揃うため、最小の差分で構造的に衝突を根絶できる。

一方、`exports.is_empty()` 経路でもエントリモジュールの公開関数を非修飾名で出力する案は、`tests/adr0131.rs:158,161` を無変更で保てる利点がある。
しかし、複数モジュールを結合した際にエントリモジュールの選び方で非修飾名の占有が揺れ、`apply_exports` の挙動が複雑になる。
そのため、本 ADR は非修飾の公開シンボル生成を明示的な `exports` / `--export` 指定時に限定し、既存の非修飾テスト 2 ファイルのみを修飾名へ更新する選択を採る。

## 参考文献

- [ADR 0120](0120-peghs-0136-parser-compilation.md)
- [ADR 0125](0125-unboxed-tuples-sums-and-state-token-elimination.md)
- [ADR 0126](0126-haskell-text-literal-utf8-and-builder-bulk-copy.md)
- [ADR 0129](0129-reclaim-runst-and-closure-heap-in-mcor.md)
- [ADR 0130](0130-force-unboxed-tuple-sum-scrutinees.md)
- [ADR 0131](0131-auto-force-ffi-return-and-reclaim-remaining-parser-heap.md)
- [ADR 0140](0140-standalone-native-host-dispatch-bs-io-and-lib-api.md)
- [ADR 0146](0146-perceus-ownership-unification-reuse-and-remove-hcon.md)
- [ADR 0155](0155-macho-data-segment-align-and-large-module-stack.md)
- `tett23/mimoid` `66476f65f6cb443a185c2b7211dcc1b29bec4eba`: `languages/haskell/src/infer.rs:218,222,3016-3022,3484,3504,3740-3742,4076,4134`、`languages/haskell/src/lower.rs:147-155,184-188,295,540-644,1625,1675-1682,3823,3864,3878,3908,3954,4068-4088,4130`、`languages/haskell/src/program.rs:972-1024,1057-1083`、`languages/haskell/tests/adr0120.rs:149-166`、`languages/haskell/tests/adr0125.rs:147`、`languages/haskell/tests/adr0126.rs:133-141,172-174`、`languages/haskell/tests/adr0129.rs:105-106,174-175,258-259`、`languages/haskell/tests/adr0130.rs:202`、`languages/haskell/tests/adr0131.rs:103-105,117,150-161,198,209,294,306`、`languages/haskell/tests/adr0146.rs:341,511-523`
- `tett23/emet ADR 0118`（`.worktrees/impl-adr-0118`、`af809412a160cc7427f40b41274610e73b0d3429`、`src/haskell_import.rs:2728-2779`）
- `tett23/peg-hs` `758ba17ac10421e1ed44ac19466b00e566a635e8`: `packages/peg-runtime/src/Peg/Runtime/Json.hs:65-66`、`packages/peg-lsp/src/Peg/Lsp/Json.hs:69-70`、`packages/peg-grammar/src/Peg/Grammar/SelfHosted.hs:22-27,32-37`、`packages/peg-grammar/src/Peg/Grammar/SelfHostedSyntax.hs:256-261,271-276`、`packages/peg-lsp/src/Peg/Lsp/JsonParser.hs:44-49`、`packages/peg-grammar/src/Peg/Grammar/Types.hs:91-92`、`packages/peg-runtime/src/Peg/Runtime/Syntax.hs:303-304,311-312,315-316`
