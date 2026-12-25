# ADR 0178: Haskell の基本ライブラリから到達しない関数のフロントエンドでの除去

Status: superseded [{"part":"実装すること の 2 の起点","by":["docs/adr/0240-keep-haskell-instance-dictionaries-on-request.md"],"kind":"supplement"},{"part":"受けいれ条件 A1 のうち、100,000 バイト未満であること","by":["docs/adr/0318-record-the-cost-of-haskell-output.md"],"kind":"replace"}]

## 文脈

`mimoid-hs` は、小さな Haskell プログラムでも、使わない `Prelude` の関数のほぼすべてを Wasm とネイティブの出力に残す。
`main = print (foldr (+) 0 (replicate 20000 (1 :: Int)))` を `optimize: true`、`EmitKind::StaticLib` で `wasm32-unknown-unknown` へ下ろすと、出力は `1,465,726` バイトになり、`512` 個の関数を export する。
同じプログラムの `aarch64-apple-darwin` の実行ファイルは `3,352,439` バイトである。

この大きさは、到達しない関数を消す仕組みが無いために生じたものではない。
`mCore` の `prune_unreachable_funcs` は、公開関数（`is_pub == true` の関数）から到達しない非公開関数を消す（[ADR 0008](0008-inlining-thunk-sinking-and-ssa-licm-cse.md)、[ADR 0022](0022-multi-module-linking-and-six-language-e2e.md)）。
しかし、`mimoid-hs` が基本ライブラリ（`mimoid-hs` が同梱し、`is_lib` として読み込む `Prelude` などのモジュール）のトップレベルの関数をすべて公開関数として作るため、`Prelude` 全体が削除の起点になり、何も消えない。

出力の大きさは、ほかの ADR の判断にも影響している。
ADR 0164（提案中。`main` に未マージ）の途中の実装では、同じプログラムの Wasm が `1,999,933` バイト（`main` の `1.364` 倍）になった。
本 ADR の試作で使わない基本ライブラリの関数を落とすと、0164 の途中の実装が増やす分は `534,207` バイトから `15,005` バイトに縮む（「調査した事項」の 6）。
したがって、増えた分のほとんどは、使わない基本ライブラリの関数に ADR 0164 のサンクの分割が作った分割地点と継続関数である。

そこで本 ADR（ベースコミット `d1692b9f1cffdc0eca5dbcdf45ac9b4e77c73604`）は、`mimoid_entry` を持つプログラムか、export を指定したプログラムについて、到達しない基本ライブラリの関数をフロントエンドで落とすことを定める。
この変更により、Wasm の export は、到達する基本ライブラリの関数と利用者の関数だけになる。

## 調査した事項

`tett23/mimoid` `d1692b9f1cffdc0eca5dbcdf45ac9b4e77c73604` を調査して確かめた事実は次のとおりである。
計測は、`compile_program`、`link_frontend_modules`、および `compile_frontend_core` を呼ぶ使い捨ての例（8 の `optimize: false` の下ろしのほかは `optimize: true`）を `aarch64-apple-darwin` で動かして得た。
本 ADR では、`main = print (foldr (+) 0 (replicate 20000 (1 :: Int)))` を「標本」と呼ぶ。

### 1. 標本の Wasm の内訳

標本の Wasm（`EmitKind::StaticLib`、`1,465,726` バイト）のセクションごとの大きさは次のとおりである。
名前セクションとデバッグ情報のセクションは無い。

| セクション | バイト |
| --- | --- |
| code | 1,419,092 |
| custom `mimoid.abi.v1` | 17,678 |
| export | 16,046 |
| data | 4,987 |
| element | 4,241 |
| function | 3,271 |
| type | 301 |
| global | 64 |
| import | 26 |
| table | 7 |
| memory | 5 |

code セクションは関数本体を `3,266` 個持つ。
大きい順の上位 3 個は `33,444`、`29,906`、`26,552` バイトで、中央値は `102` バイトである。
export セクションは `513` 個の項目を持ち、そのうち `512` 個が関数である。

### 2. 基本ライブラリの関数が公開関数になる仕組み

`mimoid-hs` の下ろしは、トップレベルの関数をすべて `push_fn` か `push_fn_with_hint` で作る。
どちらも、モジュールが基本ライブラリか（`is_lib`）にかかわらず、`simple_fn(name, true, params, body)` で `is_pub == true` の関数を作る（`languages/haskell/src/lower.rs:1683-1699`）。
基本ライブラリのモジュールは `is_lib: true` で読み込まれる（`languages/haskell/src/program.rs:656`、`languages/haskell/src/program.rs:687`）。

標本のフロントエンドの出力は関数を `975` 個持ち、そのうち `505` 個が公開関数である。
公開関数のうち `503` 個は `Prelude__` で始まる基本ライブラリの関数で、残りの 2 個は `Main__main` と `mimoid_entry` である。

`apply_exports` は、export が空で `mimoid_entry` があるときは何もしない（`languages/haskell/src/lower.rs:556-559`）。
export を指定したときだけ、`is_pub` を export の名前に一致する関数に限る（`languages/haskell/src/lower.rs:693-697`）。
したがって、export を指定しない実行ファイルでは、基本ライブラリの関数は公開関数のまま後段へ渡る。

### 3. 削除の起点と export の規則

`mCore` の `prune_unreachable_funcs` は、`f.is_pub || f.name == "main" || f.name == "mimoid_entry"` を満たす関数を起点にして、参照をたどって到達しない関数を消す（`crates/mimoid-ir/src/mcore/prune.rs:138-167`、起点の条件は `prune.rs:146`）。
`docs/specifications.md:49` も、この起点の規則を仕様として書いている。
削除の仕組み自体は、起点の規則のとおりに動いている。

Wasm のバックエンドは、`func.is_pub || func.name == "main"` を満たす関数をすべて export する（`crates/mimoid-wasm/src/wasm/mod.rs:1380`）。
そのため、基本ライブラリの `503` 個の公開関数が、削除の起点になるのに加えて Wasm の export にもなる。

### 4. 既存のフロントエンド内の到達解析

`mimoid-hs` は、任意のホストエフェクトを入れるかを決めるために、`reachable_funcs` で到達できる関数を既に数えている（`languages/haskell/src/lower.rs:304`、`languages/haskell/src/lower.rs:893-933`）。
`reachable_funcs` の起点は、export を指定したときは公開関数、`mimoid_entry` があるときは `mimoid_entry` と利用者の関数（`Out::user_funcs`）である。
export を指定したときの起点には、`Out::user_funcs` が入らない（`languages/haskell/src/lower.rs:902-908`）。
参照を集める `collect_expr_refs` は `App` と `Closure` の関数名を集めるが、`E::Var` の名前は集めない（`languages/haskell/src/lower.rs:776-891`、`E::Var` は `lower.rs:881`）。

トップレベルの関数を値として使う式は、部分適用の関数（`<名前>__pap<k>`）への `Closure` に下ろされ、その部分適用の関数の本体が元の関数を `App` で呼ぶ（`languages/haskell/src/lower.rs:1880-1902`）。
局所変数の参照は `E::Var` に下ろされる（`languages/haskell/src/lower.rs:2289-2291`）。
部分適用の関数と、ラムダを持ち上げた関数（`<モジュール>__lam<n>`）は、`is_pub == false` で `Out::funcs` に直接足され、`push_fn` を通らない（`languages/haskell/src/lower.rs:1898-1900`、`lower.rs:1910-1914`）。
型クラスのインスタンスのメソッドと辞書の関数は、`push_fn` で作られる（`languages/haskell/src/lower.rs:4249`、`lower.rs:4292`）。
`d1692b9` の `mimoid-hs` は、`FrontendCoreModule::cafs`（[ADR 0162](0162-caf-global-thunk-cells.md)）を作らない（`languages/haskell/` に `cafs` と `CafDecl` の一致が無い）。

### 5. 利用者と emet の取り込み

ホストから `Prelude__` の名前の関数を呼ぶコードは、リポジトリに無い。
`languages/`、`crates/`、`src/`、`tests/` を `"Prelude__` と `Prelude__[a-zA-Z]+\(` で検索し、Haskell の下ろしそのもの（`languages/haskell/src/`）のほかに一致は無かった。

`tett23/emet` の Haskell の取り込みは、取り込んだ Haskell のモジュールの関数の `is_pub` をすべて `false` にしている（`tett23/emet` `src/haskell_import.rs:2481`）。
emet は、export を空にして `compile_program_with_parser_and_options` を呼ぶ（`tett23/emet` `src/haskell_import.rs:1766`）。
emet は、`mimoid` と `mimoid-hs` を git の固定のリビジョン `24c4433` で参照する（`tett23/emet` `Cargo.toml:14-15`）。
本 ADR の変更の後に emet の取り込みが動くかは確かめていない。

### 6. 試作の計測

到達しない基本ライブラリの関数を落とす方式を試作し、標本の大きさを測った。
この節の値は、8 で述べる最初の版の試作で得たものである。
「0164 の途中の実装」は、ADR 0164 のベースコミット `e75ac59` に未コミットの途中の変更を載せたものである。

| 対象 | 除去なし | 除去あり |
| --- | --- | --- |
| `main` の Wasm（`StaticLib`） | 1,465,726 | 46,666 |
| 0164 の途中の実装の Wasm（`StaticLib`） | 1,999,933 | 61,671 |
| `main` の `aarch64-apple-darwin` の実行ファイル | 3,352,439 | 116,087 |
| `main` の `aarch64-apple-darwin` の静的ライブラリ | 3,890,576 | 94,600 |

除去ありの `main` の Wasm は、除去なしの `0.032` 倍である。
除去ありの Wasm は関数本体を `149` 個持ち、関数を `29` 個 export する。
除去ありの 0164 の途中の実装の Wasm は、除去ありの `main` の `1.322` 倍である。
0164 の途中の実装で分割を止めると（計測用の環境変数 `MIMOID_ZZ_NOSPLIT`）、Wasm は `46,666` バイトになり、除去ありの `main` と一致した。

試作は、`languages/haskell` のテストをすべて通った（`cargo +stable test --release --no-fail-fast --manifest-path languages/haskell/Cargo.toml -- --test-threads=4` で passed `195`、failed `0`）。
このテストには、Wasm（Node.js）とネイティブの両方で出力を比べる E2E のテストが含まれる。

### 7. 公開関数を減らす別の試作と、その不具合

基本ライブラリの関数を `is_pub == false` で作る別の方式（以下「試作 A」）も試した。
試作 A の標本の Wasm は `38,712` バイト、0164 の途中の実装の Wasm は `54,126` バイトになった。

しかし、試作 A では `languages/haskell/tests/adr0157.rs` の `adr0157_i3_i4_a2_a3_strict_text_and_seq_loops` が、Node.js で `RuntimeError: function signature mismatch` を出して失敗する。
試作 A を外した `main` では、同じテストが通る。
`is_pub` は、`mSSA` の型の推論（`crates/mimoid-ir/src/mssa/types.rs:184`、`types.rs:426`）、サンクの分割（`crates/mimoid-ir/src/mssa/thunk_split.rs:113`）、所有権（`crates/mimoid-ir/src/mssa/ownership.rs:13`）、および参照カウント（`crates/mimoid-ir/src/mssa/rc.rs:1026`）の判断にも使われる。
この不具合は、非公開関数についてのこれらの処理のどれかから生じると推測するが、原因は確かめていない。

### 8. `push_fn` の関数だけを除去の対象にした試作の不具合

6 の試作の最初の版は、`push_fn` と `push_fn_with_hint` が作った関数だけを除去の対象にし、起点を `reachable_funcs` の起点のままにした。
この版では、基本ライブラリのモジュールが作った部分適用の関数とラムダの関数（4 のとおり `push_fn` を通らない）が残り、落とした関数を `App` で呼ぶ。
標本では、残った関数のうち `171` 個の参照が、出力に無い関数を指した（例として `Prelude__const__pap1` が `Prelude__const` を呼ぶ）。
`optimize: true` では `mCore` の `prune_unreachable_funcs` がこれらを消すので、6 の計測と `languages/haskell` のテストは通る。
`optimize: false` では `prune_unreachable_funcs` が動かないため（`docs/specifications.md:49`）、標本、`main = return ()`、および `main = putStrLn "x"` の Wasm への下ろしは `unknown tail callee 'Prelude__isSpaceChar'` で、`aarch64-apple-darwin` への下ろしは `unknown function 'Prelude__isSpaceChar'` で失敗した。
除去の前の `d1692b9` では、同じ 4 通りの下ろしがすべて通る。

この不具合を直した版（「実装すること」の 1 と 2 の方式）では、標本の出力に、出力に無い関数を指す参照は `0` 個になり、`optimize: false` の Wasm とネイティブの下ろしも通った。
標本の `optimize: true` の大きさは、6 の表の除去ありの値（Wasm `46,666` バイト、実行ファイル `116,087` バイト）と同じだった。
直した版も、6 と同じコマンドで `languages/haskell` のテストを通った（passed `195`、failed `0`）。

## 実装すること

### 1. 基本ライブラリの関数名の記録

本 ADR では、基本ライブラリのモジュールを下ろす間に `Out::funcs` に足された関数を「基本ライブラリの関数」と呼ぶ。
基本ライブラリの関数には、トップレベルの関数、インスタンスのメソッド、辞書の関数、部分適用の関数、およびラムダの関数が含まれる。

`Out` に、基本ライブラリの関数の名前の集合 `lib_funcs` を足す。
`lower_program_with_exports` のモジュールを下ろすループ（`languages/haskell/src/lower.rs:191-210`）は、各モジュールの `lower_module` の前の `out.funcs.len()` を覚え、`is_lib` のモジュールでは、その位置から後に足された関数の名前をすべて `lib_funcs` に入れる。
`push_fn` と `push_fn_with_hint` は変えず、関数の `is_pub` も変えない。

### 2. 到達しない基本ライブラリの関数の除去

`lower_program_with_exports` は、`apply_exports` と任意のホストエフェクトの処理の後に、`drop_unreachable_lib_funcs` を呼ぶ。
`drop_unreachable_lib_funcs` は、`FrontendCoreModule::funcs` に `mimoid_entry` があるか export を指定したときだけ動く。
`mimoid_entry` が無く export も空のライブラリのビルドでは、関数を落とさない。

`drop_unreachable_lib_funcs` の起点は、次の三つの和集合である。

- `mimoid_entry`（あるとき）。
- export を指定したときは、`is_pub == true` の関数。
- `lib_funcs` に無いすべての関数。利用者のモジュールの関数、そのラムダと部分適用の関数、`runtime_funcs` と任意のホストエフェクトが足す `_hs_*` の関数、および `apply_exports` が作る包み関数と `<名前>__inner` の関数がこれに当たる。

`drop_unreachable_lib_funcs` は、起点から `collect_expr_refs` の参照をたどって到達しない `lib_funcs` の関数を、`FrontendCoreModule::funcs` から落とす。
`lib_funcs` に無い関数は、すべて起点なので落ちない。
起点からの到達の集合は参照について閉じているので、残る関数の参照が落とした関数を指すことは無い。
これにより、`optimize: false` でも出力が下ろせる（「調査した事項」の 8）。

### 3. 参照の収集への `Var` の追加

`collect_expr_refs` は、`E::Var` の名前も参照として集める。
「調査した事項」の 4 のとおり、関数を値として使う式は `Closure` に下ろされるので、この追加は今の下ろしでは除去の結果を変えない。
`E::Var` に関数名が入る下ろしが将来足されても、その関数を落とさないための安全側の追加である。
この変更は任意のホストエフェクトの判定（`languages/haskell/src/lower.rs:304`）にも及ぶが、集める参照が増えるだけなので、入れるホストエフェクトが減ることは無い。

### 4. 仕様書

`docs/specifications.md` の [ADR 0156](0156-qualify-exported-haskell-fn-symbols.md) を引く段落（`docs/specifications.md:243`）の後に、到達しない基本ライブラリの関数を落とす規則と、それによって Wasm の export が到達する関数だけになることを、本 ADR へのリンクつきで書く。

## 実装しないこと

基本ライブラリの関数を `is_pub == false` で作る方式（試作 A）は採らない。
「調査した事項」の 7 の `function signature mismatch` を直すことも、本 ADR の範囲に含めない。
この不具合は、範囲外の既知の不具合として残す。

到達する基本ライブラリの関数は、今までどおり公開関数のまま残り、Wasm の export に出る。
これらを export から外すことは、試作 A の不具合を直した後の別の ADR で決める。

`mCore` の `prune_unreachable_funcs` の起点の規則と、Wasm とネイティブのバックエンドの export の規則は変えない。
`mimoid_entry` が無く export も空のライブラリのビルドの export も変えない。

ADR 0164 が予定する標本の大きさの予算（`main` の `1.10` 倍）の値の見直しは、本 ADR では行わない。
本 ADR は `docs/budgets.md` と `docs/budgets-nightly.md` に行を足さず、標本の大きさの上限はテストで確かめる。

## 型とデータ構造

`languages/haskell/src/lower.rs` の `Out` に、次のフィールドを足す。

```rust
struct Out {
    // ... 既存のフィールド（`user_funcs` を含む）
    /// Names of every function pushed to `funcs` while lowering a base library module.
    lib_funcs: BTreeSet<String>,
}

fn drop_unreachable_lib_funcs(
    core: &mut FrontendCoreModule,
    lib_funcs: &BTreeSet<String>,
    has_exports: bool,
);
```

## 不変条件

- I1: `mimoid_entry` を持つか export を指定したプログラムでは、`compile_program` の出力に残る基本ライブラリの関数は、すべて「実装すること」の 2 の起点から `App`、`Closure`、または `Var` の参照をたどって到達できる。
- I2: 起点から到達できる関数は、除去の前後で同じ集合のまま `compile_program` の出力に残る。
- I3: `mimoid_entry` が無く export も空のライブラリのビルドでは、`compile_program` の出力の関数の一覧は除去の前と同じである。
- I4: 基本ライブラリの関数でない関数（利用者のモジュールの関数と `_hs_*` の関数を含む）は、到達しなくても `compile_program` の出力に残る。
- I5: `compile_program` の出力の関数の `App` と `Closure` の参照は、すべて出力にある関数を指す。したがって、`optimize: false` でも Wasm とネイティブへの下ろしが、関数が無いことで失敗しない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 基本ライブラリの関数を使わない `main = return ()` | 基本ライブラリの関数のうち、起点から到達しないものがすべて落ちる | I1 |
| 基本ライブラリの関数を一つだけ使う `main = putStrLn "x"` | `Prelude__putStrLn` と、そこから到達する関数だけが残る | I1, I2 |
| 標本 | `Prelude__filter` が落ち、`Main__main` が残る | I1, I2 |
| 基本ライブラリの関数を値として渡す `main = print (foldr (+) 0 (map id [1, 2 :: Int]))` | `Prelude__id` が残り、出力が `3` である | I2 |
| `main` から呼ばれない利用者の関数 `unused = filter even` を持つプログラム | `unused` と、そこから到達する `Prelude__filter` が残る | I2, I4 |
| `mimoid_entry` の無いライブラリのモジュール（export は空） | 関数の一覧が除去の前と同じである | I3 |
| export に利用者の関数を一つ指定したライブラリ | 起点から到達しない基本ライブラリの関数が落ちる | I1, I2 |
| 標本、`main = return ()`、`main = putStrLn "x"` を `optimize: false` で下ろす | 出力に無い関数への参照が無く、Wasm と `aarch64-apple-darwin` への下ろしが通る | I5 |

## 受けいれ条件

- A1: `languages/haskell/tests/adr0178.rs` を足し、標本を `optimize: true`、`EmitKind::StaticLib` で `wasm32-unknown-unknown` へ下ろした出力が `100,000` バイト未満で、`Prelude__filter` のバイト列を含まない。
- A2: `languages/haskell` の既存のテストが、本 ADR の実装の後もすべて通る。
- A3: 本 ADR の実装を入れた `mimoid` で、`tett23/emet` の Haskell の取り込みのテストが通る。
- A4: `languages/haskell/tests/adr0178.rs` で、標本、`main = return ()`、`main = putStrLn "x"` の `compile_program` の出力に出力に無い関数への参照が無く、`optimize: false` の Wasm（`EmitKind::StaticLib`）と `aarch64-apple-darwin` への下ろしが通る。

## テスト設計

`languages/haskell/tests/adr0178.rs` に次のテストを書き、実装の前に失敗することを確かめる。

- `adr0178_i1_i2_drop_unreachable_base_library_functions`: 標本と、不変条件の表の `main = return ()`、`main = putStrLn "x"`、export を指定したライブラリについて、`compile_program` の出力に到達しない基本ライブラリの関数が無いことと、到達する関数が残ることを確かめる。
- `adr0178_i2_keep_base_library_function_passed_as_value`: 値として渡した `Prelude__id` が残り、Wasm とネイティブの出力が `3` であることを、`assert_e2e_wasm_and_native` で確かめる。
- `adr0178_i3_library_without_entry_keeps_all_functions`: `mimoid_entry` の無いモジュールで、関数の一覧が変わらないことを確かめる。
- `adr0178_i4_keep_unreachable_user_and_runtime_functions`: `main` から呼ばれない利用者の関数と `_hs_*` の関数が残ることを確かめる。
- `adr0178_i5_a4_no_dangling_refs_and_lowers_without_optimize`: A4 の三つのプログラムで、出力の関数の `App` と `Closure` の参照がすべて出力の関数を指すことと、`optimize: false` の下ろしが通ることを確かめる。
- `adr0178_a1_sample_wasm_is_small_and_has_no_unreachable_export`: A1 の大きさと `Prelude__filter` を確かめる。

A1、A4、および不変条件のテストは `languages/haskell/tests/` に置くので、A2 とともに CI の `languages` と `haskell-e2e` の系統で確かめる（`.github/workflows/ci.yml:191`、`ci.yml:377`）。
A3 は手で確かめる。
emet は `mimoid` を git の固定のリビジョンで参照し（「調査した事項」の 5）、`mimoid` の CI は emet を取得しないので、`mimoid` の CI では A3 を自動で確かめられないためである。
`tett23/emet` の `Cargo.toml` の `mimoid` と `mimoid-hs` の参照を本 ADR の実装のコミットに替え、`--features haskell-import` で emet のテストを動かし、すべて通ることを確かめる。

## トレードオフ

第一の代替案である、基本ライブラリの関数を `is_pub == false` で作る方式（試作 A）は採らない。
試作 A は、到達する基本ライブラリの関数も export から外し、標本の Wasm をさらに `7,954` バイト小さくする。
しかし、試作 A は `adr0157_i3_i4_a2_a3_strict_text_and_seq_loops` を `function signature mismatch` で失敗させ、原因が `mSSA` の複数の処理のどれにあるかは分かっていない。

第二の代替案である、`mCore` の `prune_unreachable_funcs` の起点の規則を変える方式は採らない。
`mCore` は、関数がどの言語のどのモジュールから来たかを知らないためである。
この方式には、`FrontendFunc` に新しいフィールドを足し、6 言語のフロントエンドの契約を変える必要がある。

本 ADR の方式は、`mimoid-hs` の中だけで閉じ、公開関数の意味と後段の処理を変えない。
その代わりに、到達する基本ライブラリの関数は公開関数のまま Wasm の export に残り、`is_pub` に依存する最適化の対象からも外れたままになる。
また、Wasm の export の範囲が `512` 個から到達する関数だけになるため、ホストから `Prelude__` の関数を名前で呼ぶ利用者がいれば、その呼び出しは壊れる。
「調査した事項」の 5 のとおり、リポジトリにそのような呼び出しは無い。

## 参考文献

- [ADR 0008: 小関数インライン展開、条件付きサンク沈降、および純粋性に基づく投機的 LICM と CSE](0008-inlining-thunk-sinking-and-ssa-licm-cse.md)
- [ADR 0022: 複数モジュールの MCore 静的リンクと 6 言語 E2E 実行基盤](0022-multi-module-linking-and-six-language-e2e.md)
- [ADR 0156: 公開 Haskell トップレベル関数シンボルのモジュール修飾と `apply_exports` の解決整合](0156-qualify-exported-haskell-fn-symbols.md)
- [ADR 0157: 深いサンク強制連鎖と標準ライブラリ文字列連結のスタック消費削減](0157-reduce-deep-thunk-force-stack-depth.md)
- [ADR 0162: トップレベルの 0 引数束縛を CAF にする大域サンクセル](0162-caf-global-thunk-cells.md)
- ADR 0164: 関数呼び出しを経る深い強制の末尾文脈 `yield` とヒープ上の継続（提案中。`main` に未マージで、`impl/adr-0164` ブランチの `e75ac59` にある）
- `tett23/mimoid` `d1692b9f1cffdc0eca5dbcdf45ac9b4e77c73604`: `languages/haskell/src/lower.rs:191-210,304,556-559,693-697,776-891,893-933,1683-1699,1880-1914,2289-2291,4249,4292`、`languages/haskell/src/program.rs:656,687`、`crates/mimoid-ir/src/frontend_ir.rs:85`、`crates/mimoid-ir/src/mcore/prune.rs:138-167`、`crates/mimoid-wasm/src/wasm/mod.rs:1380`、`crates/mimoid-ir/src/mssa/types.rs:184,426`、`crates/mimoid-ir/src/mssa/thunk_split.rs:113`、`crates/mimoid-ir/src/mssa/ownership.rs:13`、`crates/mimoid-ir/src/mssa/rc.rs:1026`、`docs/specifications.md:49,243`、`.github/workflows/ci.yml:191,377`
- `tett23/emet` `4d3ab5a`: `src/haskell_import.rs:1766,2481`、`Cargo.toml:14-15`
