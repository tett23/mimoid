# ADR 0240: `main` を持つ Haskell のビルドで到達しない辞書を落とし、呼び出し元が求めたときは全てのインスタンスの辞書を残す

Status: superseded {"depends":["docs/adr/0178-drop-unreachable-haskell-base-library-functions.md"],"changes":[{"part":"A3 の「`2,000,000` バイト未満」と、テスト設計の `adr0240_a3_sample_with_option_has_an_upper_bound`","by":["docs/adr/0289-check-reachability-instead-of-size-with-all-haskell-instances.md"],"kind":"replace"}]}

## 文脈

[ADR 0166](0166-expose-instances-in-haskell-interface.md) は、`HaskellInterface::instances` に読み込んだ全てのモジュールのインスタンスを並べ、`HaskellDict` が参照する `core_symbol` は同じ `HaskellCompileOutput` の `core` に必ず定義がある、と決めた。
[ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md) は、`mimoid_entry` を持つか export を指定したプログラムで、起点から到達しない基本ライブラリの関数を落とすと決めた。
基本ライブラリのインスタンスの辞書（インスタンスのメソッドを並べた値）を作る関数も基本ライブラリの関数なので、[ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md) の除去の対象になる。
そのため、`main` を持つビルドでは、`instances` に並ぶインスタンスの多くの辞書が `core` から消え、[ADR 0166](0166-expose-instances-in-haskell-interface.md) の保証が破れる。

逆に、全ての辞書を除去の起点に加えると、[ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md) の効果がほぼ消える。
[ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md) の標本（`main = print (foldr (+) 0 (replicate 20000 (1 :: Int)))`）の Wasm は `1,335,879` バイトになり、[ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md) A1 の `100,000` バイト未満を満たさない（「調査した事項」の 3）。

一方で、`tett23/emet` は `main` を持つ Haskell のモジュールも取り込む（「調査した事項」の 4）。
今の emet は `instances` を読まないが、`tett23/emet ADR 0153` は、型クラスの制約を持つ Haskell の関数の呼び出しを別の ADR に残している。
その呼び出しには、モジュールが `main` を持つかに関係なく、全てのインスタンスの辞書が要る。
したがって、辞書を残すかを `main` の有無だけで決めると、emet が `main` を持つモジュールを取り込んだときに、`Eq Int` などの辞書がまた無くなる。

そこで本 ADR は、辞書を残すかを、`main` の有無と、呼び出し元が明示する選択肢 `keep_all_instances`（「実装すること」の 1）の二つで決める。
`main` の無いライブラリのビルドと、選択肢を有効にしたビルドでは、全てのインスタンスの辞書を残す。
`main` を持ち、選択肢を有効にしないビルドでは、到達しない辞書を落とし、`instances` を定義の残るインスタンスに絞る。
本 ADR は [ADR 0166](0166-expose-instances-in-haskell-interface.md) の一部を置き換え、[ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md) の除去の起点を補う。

## 調査した事項

`tett23/mimoid` の [ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md) の実装のブランチ `impl/adr-0178`（PR 131、`d8bc3d367691856b0efe4fa1d0bee70f277352e9`）と、`tett23/emet` の `origin/main`（`ab32fb548cefaa3ec1a8ba1893c27d8097cccbd9`）を調べた。
計測は `aarch64-apple-darwin` で行った。

### 1. 失敗するテストと、その場合

`impl/adr-0178` で次のコマンドを動かすと、`adr0166_i5_dictionary_symbols_are_defined` が失敗する。

```sh
cd languages/haskell
cargo +stable test --release --test adr0166 -- adr0166_i5
```

失敗の出力は、`tests/adr0166.rs:632:13` の ``assertion `left == right` failed: Eq Prelude.Int``、`left: None`、`right: Some(0)` である。

このテスト（`languages/haskell/tests/adr0166.rs:616`）は、`M` だけの場合と、`Main` と `M` の場合の二つをコンパイルする。
どちらの場合が失敗するかを分けるため、場合ごとに `instances` の `core_symbol` が `core` に無い数を数える使い捨てのテストを足して動かした（動かした後に消した）。
結果は次の表のとおりである。
「`main` を持つ `M`」は、`M` から `import Data.Map.Strict (Map)` の行を除き、末尾に `main :: IO ()` と `main = print (Red == Green)` を足したモジュールだけをコンパイルした場合である。
`Data.Map.Strict` を読み込まないので、`instances` の数が `M` だけの場合より少ない。

| 場合 | `mimoid_entry` | `instances` の数 | 定義の無い数 | 最初の定義の無いインスタンス |
| --- | --- | --- | --- | --- |
| `M` だけ | 無い | 126 | 0 | なし |
| `Main` と `M`（`Main` が先） | ある | 126 | 122 | `Eq Prelude.Int` |
| `main` を持つ `M` | ある | 118 | 114 | `Eq Prelude.Int` |

したがって、失敗するのは `Main` と `M` の場合である。
`main` を持つ `M` も、`Main` と `M` の場合と同じく辞書を失う。

### 2. `main` と除去の関係

`mimoid-hs` は、最初のソースのモジュールを入口とし（`languages/haskell/src/program.rs:932` の `is_entry: i == 0`）、入口のモジュールが `main` を定義するときだけ `_hs_main` と `mimoid_entry` を作る（`languages/haskell/src/lower.rs:4072-4079`）。
入口が `Main` という名前のモジュールである必要は無い（1 の表の「`main` を持つ `M`」で `mimoid_entry` があった）。
[ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md) の `drop_unreachable_lib_funcs` は、`mimoid_entry` が無く export も空のときは何も落とさない（`languages/haskell/src/lower.rs:389-390`）。

`HaskellInterface` は、下ろす前に `Program::instances` の全てから作られる（`languages/haskell/src/program.rs:1084`、`program.rs:1194`）。
`core` は、その後の `lower_program_with_exports` で作られる（`languages/haskell/src/program.rs:1207`）。
そのため、`instances` は除去の結果を知らない。

export を指定する公開の経路は `compile_program_with_exports` だけで、既定の `HaskellCompileOptions` を使い、`core` だけを返して `HaskellInterface` を返さない（`languages/haskell/src/program.rs:1158-1165`）。
CLI の経路の `compile_source` も、`HaskellInterface` を返さない `compile_program` を呼ぶ（`languages/haskell/src/lower.rs:136-141`）。

`HaskellCompileOptions` は `policy` と `external_symbols` の二つの公開のフィールドを持ち、`Default` を導出する（`languages/haskell/src/program.rs:195-200`）。
`languages/haskell/tests/` には、この構造体をフィールドを並べて組み立てる箇所が 14 か所ある（`adr0118.rs` 4、`adr0119.rs` 4、`adr0134.rs` 3、`adr0137.rs` 1、`adr0139.rs` 1、`adr0140.rs` 1）。

`resolve_instance` は、`instances` を先頭から見て、最初に合ったインスタンスを選ぶ（`languages/haskell/src/program.rs:140`、`program.rs:149`）。
[ADR 0166](0166-expose-instances-in-haskell-interface.md) の調査の 3 のとおり、`C [Int]` の後の `C [a]` のような重なりは型推論で通る。

### 3. 全ての辞書を残したときの大きさ

全てのインスタンスの辞書の関数（`Program::instances` の各 `InstInfo::sym`）を `drop_unreachable_lib_funcs` の起点に加える変更を試しに入れ、1 と同じ使い捨てのテストで測った（測った後に戻した）。

| 対象 | 除去だけ（[ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md)） | 全ての辞書を起点に加えたとき |
| --- | --- | --- |
| 標本の Wasm（`optimize: true`、`EmitKind::StaticLib`、`wasm32-unknown-unknown`） | 47,010 | 1,335,879 |
| `Main` と `M` の定義の無いインスタンスの数 | 122 | 0 |
| `main` を持つ `M` の定義の無いインスタンスの数 | 114 | 0 |

この変更を入れた状態では、`adr0166_i5_dictionary_symbols_are_defined` は通った（`passed 1`、`failed 0`）。

### 4. emet の Haskell の取り込み

emet は、`mimoid` と `mimoid-hs` を `d1692b9f1cffdc0eca5dbcdf45ac9b4e77c73604` で参照する（`tett23/emet` `Cargo.toml:14-15`）。
この版の `HaskellInterface` は `instances` を持たず、emet は `HaskellInterface` を `module_name`、`exports`、`data_types` の三つのフィールドで分解する（`tett23/emet` `src/haskell_import.rs:2739-2743`）。
emet の `src/` には `resolve_instance` も `interface.instances` も無い（`git grep` で一致が無い）。

emet の `compile_bundle` は、依存の全てのモジュールのファイルを一つの並びにして `compile_program_with_parser_and_options` に渡す（`tett23/emet` `src/haskell_import.rs:1826-1833`）。
並びは、依存の名前の `BTreeMap` の順に、各依存のファイルの順で作られ（`src/haskell_import.rs:1737`、`src/haskell_import.rs:1753`、`src/haskell_import.rs:1791`）、その先頭のファイルが mimoid の入口になる（`src/haskell_import.rs:1862`）。
渡す `HaskellCompileOptions` は、`policy: HaskellSubsetPolicy::Standard` と、Emet の関数の外部シンボルである（`src/haskell_import.rs:1801-1804`）。
emet は、この呼び出しの `core` を取り込みの本体に使い（`src/haskell_import.rs:1921`）、そこから `mimoid_entry` と `_hs_main` だけを除く（`src/haskell_import.rs:2541-2543`）。
したがって、入口のファイルが `main` を定義していれば、emet のビルドは [ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md) の除去の対象になる。
入口が `main` を定義するかは、依存の名前とファイルの順で決まり、取り込む人が選ぶものではない。

`tett23/emet ADR 0153`（`docs/adr/0153-keep-haskell-types-distinct.md:474-481`）は、型クラスの制約を持つ Haskell の関数を `E03006` で拒み、呼び出しを許すことは別の ADR で決める、とする。
同じ箇所は、辞書を作るには `tett23/mimoid ADR 0180` の仕組みが要る、と書く。
[ADR 0166](0166-expose-instances-in-haskell-interface.md) が引く `tett23/emet ADR 0143` は、指示者が取り下げた（同 `0153-keep-haskell-types-distinct.md:552`）。

## 実装すること

### 1. 呼び出し元の選択肢 `keep_all_instances`

`HaskellCompileOptions` に `keep_all_instances: bool` を足す。
既定の値は `false` である。
`true` は、呼び出し元が全てのインスタンスの辞書を求めることを表し、`main` の有無に関係なく効く。
本 ADR では、`keep_all_instances` を `true` にすることを「選択肢を有効にする」と呼ぶ。

### 2. 除去の起点

`lower_program_with_exports` に `keep_all_instances: bool` の引数を足し、`compile_loaded_with_options_and_exports` から `HaskellCompileOptions::keep_all_instances` を渡す。
`lower_program` は `false` を渡す。
`compile_sources_with_exports` は既定の `HaskellCompileOptions` を使うので、`false` が渡る。

`keep_all_instances` が `true` のとき、`drop_unreachable_lib_funcs` は、`Program::instances` の全ての `InstInfo::sym` を起点に加える。
起点から到達する関数（インスタンスのメソッドと、それが呼ぶ関数）も残る。
[ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md) の起点の残りの規則と、除去を行う条件（`mimoid_entry` があるか export を指定したとき）は変えない。

### 3. ビルドごとの扱い

ビルドごとの辞書の扱いは次の表のとおりである。
本 ADR では、入口のモジュールが `main` を定義し、出力に `mimoid_entry` があるビルドを「`main` を持つビルド」と呼ぶ。
入口でないモジュールの `main` は、ビルドの扱いに関係しない（`mimoid_entry` を作らない）。

| ビルド | `keep_all_instances` | 辞書 | `instances` |
| --- | --- | --- | --- |
| `main` の無いビルド（export は空） | `false` | 全て残る（[ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md) が何も落とさない） | 全てのインスタンス |
| `main` の無いビルド（export は空） | `true` | 全て残る | 全てのインスタンス |
| `main` を持つビルド | `false` | 到達しない基本ライブラリの辞書が落ちる | 定義の残るインスタンスだけ |
| `main` を持つビルド | `true` | 全て残る | 全てのインスタンス |
| export を指定したビルド | 選べない（既定の `false`） | 到達しない基本ライブラリの辞書が落ちる | 返さない |

`main` も定義するライブラリのモジュールを入口に置いたビルドは、`main` を持つビルドとして扱う。
同じモジュールを入口でない位置に置いたときは、上のとおり、その `main` は扱いに関係しない。
mimoid は、入口の `main` が実行のためのものか、取り込まれるライブラリの付録かを区別できないからである。
そのようなモジュールを取り込み、型クラスの制約を持つ関数を辞書つきで呼ぶ呼び出し元は、`keep_all_instances` を `true` にする。
emet が制約を持つ関数の呼び出しを入れるときは、`compile_bundle` の `HaskellCompileOptions` で `keep_all_instances` を `true` にする必要がある。
これは emet の側の ADR で決める。

利用者のモジュールのインスタンスの辞書は、[ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md) I4 のとおり、どのビルドでも残る。
落ちるのは、基本ライブラリのインスタンスの辞書だけである。

### 4. インスタンスの表の絞り込み

`compile_loaded_with_options_and_exports` は、`core` を作った後に、`HaskellInterface` のインスタンスを二つに分ける。
`instances` には、辞書の関数が `core.funcs` に残るインスタンスだけを、元の順で残す。
全てのインスタンスの表は、型推論が調べる順のまま、`HaskellInterface` の非公開のフィールド `instance_table` に持つ。
辞書が残る限り、`instances` は [ADR 0166](0166-expose-instances-in-haskell-interface.md) の表と同じ内容になる。

### 5. 落ちた辞書を選んだときの `resolve_instance`

`resolve_instance` は、照合を `instance_table` で行い、[ADR 0166](0166-expose-instances-in-haskell-interface.md) と同じインスタンスを選ぶ。
選んだインスタンスの木に、辞書の関数が `core` に無いインスタンスがあるときは、`HaskellDictError::Dropped` を返す。
`Dropped` が持つ制約は、木を前提の順の深さ優先で、親を子より先に見て、辞書の無いインスタンスを最初に見つけた節の制約である。
エラーの順は、[ADR 0166](0166-expose-instances-in-haskell-interface.md) の `OpenType`、`TooDeep`、`NoInstance` の後に `Dropped` を置く。
つまり、木が最後まで解けたときだけ `Dropped` を調べる。

照合を絞った `instances` で行う方式は採らない。
絞った表では、落ちた `C [Int]` の代わりに、後に宣言して残った `C [a]` が合い、型推論と違う辞書を返しうるからである。
この誤りは型の検査では見つからず、誤った値になる（[ADR 0166](0166-expose-instances-in-haskell-interface.md) のトレードオフ）。
また、絞った表では、インスタンスがあるのに `NoInstance` を返し、呼び出し元は選択肢を有効にすればよいと知ることができない。
基本ライブラリに、この重なりを生むインスタンスの組があるかは確かめていない。

### 6. 仕様書

`docs/specifications.md` の [ADR 0166](0166-expose-instances-in-haskell-interface.md) を引く段落（`HaskellInterface::instances` を説明する段落）に、本 ADR へのリンクつきで次を書く。

- `keep_all_instances` の意味と既定の値。
- 3 の表の扱い。
- `instances` が定義の残るインスタンスだけを並べること。
- `resolve_instance` の `Dropped` とエラーの順。

[ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md) を引く段落に、`keep_all_instances` が `true` のときは全ての辞書の関数が起点に加わることを、本 ADR へのリンクつきで書く。

### 7. 既存のテストの直し

`languages/haskell/tests/` で `HaskellCompileOptions` をフィールドを並べて組み立てる 14 か所に、`keep_all_instances: false` を足す。
`adr0166_i5_dictionary_symbols_are_defined` は、`M` だけの場合を残し、`Main` と `M` の場合を本 ADR のテスト（「テスト設計」）に移す。

### 8. ほかの ADR のステータス

本 ADR を採択したら、[ADR 0166](0166-expose-instances-in-haskell-interface.md) のステータスの変更の配列に、次の要素を足す。

```json
{"part":"インスタンスの表と、辞書の渡し方の約束のうち、全てのインスタンスを並べ、その辞書の定義を core に保証する部分","by":["docs/adr/0240-keep-haskell-instance-dictionaries-on-request.md"],"kind":"replace"}
```

[ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md) のステータスは、`superseded` に次の要素を一つ持つ配列で変える。

```json
[{"part":"実装すること の 2 の起点","by":["docs/adr/0240-keep-haskell-instance-dictionaries-on-request.md"],"kind":"supplement"}]
```

## 実装しないこと

選択肢の既定の値を `true` にすることはしない。
既定を `true` にすると、[ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md) の標本が [ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md) A1 を満たさなくなる（「調査した事項」の 3）。

使う辞書だけを呼び出し元が名前で指定する選択肢は、本 ADR では作らない。
呼び出し元が使う型は、`resolve_instance` を呼ぶまで決まらないことがあるためである。

`compile_program_with_exports` に選択肢を足すことはしない。
この経路は `HaskellInterface` を返さないので、辞書を残しても呼び出し元は解けない。

emet の `compile_bundle` の変更と、emet の `mimoid` の版を上げることは、本 ADR の範囲に含めない。
emet が版を上げるときは、`HaskellCompileOptions` の組み立て（`tett23/emet` `src/haskell_import.rs:1801-1808`）にフィールドを足し、`HaskellInterface` の分解（`src/haskell_import.rs:2739-2743`）を `..` を使う形に直す必要がある。

[ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md) の、`mimoid_entry` も export も無いビルドでは何も落とさない規則は変えない。

## 型とデータ構造

```rust
// languages/haskell/src/program.rs
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HaskellCompileOptions {
    pub policy: HaskellSubsetPolicy,
    pub external_symbols: Vec<HaskellExternalSymbol>,
    /// Keep the dictionary of every instance, even in a build whose entry defines `main`.
    pub keep_all_instances: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HaskellInterface {
    pub module_name: String,
    pub exports: Vec<HaskellExportSig>,
    pub data_types: Vec<HaskellDataSig>,
    /// The instances whose dictionary is defined in `core`, in the order of `instance_table`.
    pub instances: Vec<HaskellInstanceSig>,
    /// Every instance of the program, in the order in which type inference tries them.
    instance_table: Vec<HaskellInstanceSig>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HaskellDictError {
    NoInstance(Pred),
    OpenType(Pred),
    TooDeep(Pred),
    /// The instance chosen for this constraint lost its dictionary to the drop of ADR 0178.
    Dropped(Pred),
}

// languages/haskell/src/lower.rs
pub fn lower_program_with_exports(
    prog: &Program,
    mods: &[LowerModule],
    exports: &[String],
    keep_all_instances: bool,
) -> R<FrontendCoreModule>;
```

`HaskellInterface` が非公開のフィールドを持つので、クレートの外では、この構造体をフィールドを並べて組み立てることも、`..` を使わずに分解することもできなくなる。

## 不変条件

- I1: どのビルドでも、`HaskellInterface::instances` の各インスタンスの `core_symbol` は、同じ出力の `core` に、引数の数が `context` の長さの関数として定義がある。
- I2: `main` の無いビルド（export は空）と、`keep_all_instances` が `true` のビルドでは、`instances` は `Program::instances` の全てを同じ順で並べる。
- I3: `main` を持ち `keep_all_instances` が `false` のビルドでは、出力の関数の一覧は [ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md) の実装と同じであり、`instances` は `Program::instances` のうち辞書の定義が残るものを同じ順で並べる。
- I4: どのビルドでも、`resolve_instance` が `Ok` で返す `HaskellDict` の全ての `core_symbol` は、`core` に定義がある。
- I5: `resolve_instance` は、`keep_all_instances` が `true` のビルドで返すインスタンスの木と同じ木を選び、その木に辞書の無いインスタンスがあれば、前提の順の深さ優先で親を先に見て最初のものの制約を持つ `Dropped` を返す。
- I6: 入口のモジュールが `main` を定義するかは、`keep_all_instances` が `true` のビルドの `instances` と `core` の辞書の関数の集合を変えない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `M` だけ（`main` が無い）、既定 | 126 個の全てのインスタンスに定義がある | I1, I2 |
| `Main` と `M`、既定 | `instances` は定義の残るものだけで、`Eq Prelude.Int` を含まない | I1, I3 |
| `Main` と `M`、既定、`resolve_instance("Eq", Int)` | `Dropped(Eq Int)` | I4, I5 |
| `Main` と `M`、既定、`resolve_instance("Eq", M.Color)` | `Ok`（利用者の辞書は残る） | I4 |
| `Main` と `M`、選択肢を有効にする | 全てのインスタンスに定義があり、`Eq`、`Ord`、`Show` の `[(M.Color, Int)]` が解ける | I1, I2, I4 |
| `main` を持つ `M`、既定 | `Main` と `M` と同じく絞られる | I1, I3 |
| `main` を持つ `M`、選択肢を有効にする | `main` を消した `M` を選択肢を有効にしてコンパイルしたときと、`instances` と辞書の関数の集合が同じ | I2, I6 |
| `instance_table` が `C [Int]`（辞書なし）、`C [a]`（辞書あり）の順で、`C [Int]` を解く | `Dropped(C [Int])`、`C [a]` の辞書は返さない | I5 |
| `instance_table` が `D a => D [a]`（辞書なし）、`D Int`（辞書なし）で、`D [Int]` を解く | 親を先に見るので `Dropped(D [Int])` | I5 |
| `instance_table` が `D a => D [a]`（辞書あり）、`D Int`（辞書なし）で、`D [Int]` を解く | `Dropped(D Int)` | I5 |
| 標本、既定 | [ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md) と同じ関数の一覧 | I3 |

## 受けいれ条件

- A1: `languages/haskell/tests/adr0240.rs` が I1 から I4 と I6 を確かめ、`languages/haskell/src/program.rs` の単体テストが I5 を確かめる。
- A2: [ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md) A1（`adr0178_a1_sample_wasm_is_small_and_has_no_unreachable_export`）が、本 ADR の実装の後も通る。標本は既定の選択肢でコンパイルするので、大きさは [ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md) の実装と同じ `47,010` バイトのままである。
- A3: `languages/haskell/tests/adr0240.rs` で、標本を `keep_all_instances: true` でコンパイルして [ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md) A1 と同じく下ろした Wasm が、`Prelude__filter` を含まず、`2,000,000` バイト未満である。これは、選択肢を有効にしたときの大きさが増え続けないことを見る上限であり、「調査した事項」の 3 の `1,335,879` バイトに余裕を持たせた値である。
- A4: `languages/haskell` の既存のテストが、本 ADR の実装の後もすべて通る。`adr0166_i5_dictionary_symbols_are_defined` は、「実装すること」の 7 のとおり `M` だけの場合で通る。
- A5: `docs/specifications.md` に、「実装すること」の 6 の内容がある。

## テスト設計

`languages/haskell/tests/adr0240.rs` に次のテストを書き、実装の前に失敗することを確かめる。
入力の `M` と `Main` は、`adr0166_i5_dictionary_symbols_are_defined` と同じソースを使う。
`main` を持つ `M` は、「調査した事項」の 1 と同じソースを使う。

- `adr0240_i1_i2_library_without_main_keeps_every_instance`: `M` だけを既定の選択肢と `keep_all_instances: true` でコンパイルし、`instances` が全てのインスタンスで、各 `core_symbol` に定義があることを確かめる。
- `adr0240_i1_i3_program_lists_only_defined_instances`: `Main` と `M`、および `main` を持つ `M` を既定の選択肢でコンパイルし、`instances` の各 `core_symbol` に定義があることと、`Eq Prelude.Int` が `instances` に無いことを確かめる。
- `adr0240_i4_i5_resolve_reports_dropped_dictionaries`: `Main` と `M` を既定の選択肢でコンパイルし、不変条件の表の `resolve_instance` の二つの入力の結果を確かめる。`Ok` の結果は、全ての `core_symbol` に定義があることを確かめる。
- `adr0240_i1_i2_i4_keep_all_instances_with_main`: `Main` と `M` を `keep_all_instances: true` でコンパイルし、[ADR 0166](0166-expose-instances-in-haskell-interface.md) I5 のテストと同じく、`instances` の全てと、`Eq`、`Ord`、`Show` の `[(M.Color, Int)]` の辞書の全ての `core_symbol` に定義があることと、`Prelude`、`Data.Map.Internal`、`M` のインスタンスがあることを確かめる。
- `adr0240_i2_i6_library_with_main_keeps_every_instance_on_request`: `main` を持つ `M` と、`main` を消した `M` を `keep_all_instances: true` でコンパイルし、`instances` と辞書の関数の名前の集合が同じことを確かめる。
- `adr0240_i3_sample_without_option_matches_adr0178`: 標本の出力の関数の名前の一覧が、`compile_program` の出力と `HaskellCompileOptions::default()` の `compile_program_with_options` の出力とで同じことを確かめる。
- `adr0240_a3_sample_with_option_has_an_upper_bound`: A3 の大きさと `Prelude__filter` を確かめる。

`languages/haskell/src/program.rs` の単体テストに次を書く。

- `adr0240_i5_dropped_specific_instance_is_not_replaced_by_general`: `instance_table` を `C [Int]`、`C [a]` の順で組み、`instances` に `C [a]` だけを入れた `HaskellInterface` で `C [Int]` を解き、`Dropped(C [Int])` を確かめる。
- `adr0240_i5_dropped_reports_the_parent_first`: 不変条件の表の `D` の二つの入力の結果を確かめる。

基本ライブラリにこれらの重なりと欠けがあるかは確かめていないので、非公開のフィールドを使う単体テストにする。

A1 から A4 のテストは `languages/haskell/tests/` と `languages/haskell/src/` にあるので、CI の `languages` と `haskell-e2e` の系統で確かめる。
A5 は、実装の PR のレビューで確かめる。

## トレードオフ

第一の代替案は、辞書を残すかを入口の `main` の有無だけで決める方式である。
この方式は選択肢を足さずに済む。
しかし、emet の入口は依存の名前とファイルの順で決まり（「調査した事項」の 4）、入口が `main` を定義すると、emet は辞書を失う。
呼び出し元には、それを避ける手段が無い。

第二の代替案は、`HaskellInterface` を返す経路（`compile_program_with_options` と `compile_program_with_parser_and_options`）では常に全ての辞書を残す方式である。
CLI の経路と `compile_program` は小さいまま保てる。
しかし、`HaskellInterface` を返す経路を使っても、インスタンスを読まない呼び出し元がある。
今の emet がそうであり（「調査した事項」の 4）、この方式では、使わない辞書のために `main` を持つビルドが標本で `1,335,879` バイトの大きさになる。

第三の代替案は、全てのビルドで全ての辞書を残し、[ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md) の除去を辞書の関数に及ぼさない方式である。
[ADR 0166](0166-expose-instances-in-haskell-interface.md) は変えずに済むが、[ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md) A1 を満たさない（「調査した事項」の 3）。

本 ADR の方式は、選択肢を一つ足し、`main` を持つビルドの `instances` の意味を変える。
その代わりに、`main` を持つビルドを既定のまま使う呼び出し元は、`resolve_instance` から `Dropped` を受け取りうる。
`Dropped` は、選択肢を有効にすれば解けることを示すので、呼び出し元は誤った辞書ではなくエラーを得る。

## 参考文献

- [ADR 0166: `HaskellInterface` で Haskell のインスタンスを解き、辞書を作る方法を返す](0166-expose-instances-in-haskell-interface.md)
- [ADR 0178: Haskell の基本ライブラリから到達しない関数のフロントエンドでの除去](0178-drop-unreachable-haskell-base-library-functions.md)
- [ADR 0180](0180-identify-haskell-classes-by-qualified-name.md)
- `tett23/emet ADR 0153`（`docs/adr/0153-keep-haskell-types-distinct.md`）
- `tett23/mimoid` `d8bc3d367691856b0efe4fa1d0bee70f277352e9`（`impl/adr-0178`）: `languages/haskell/src/program.rs:140,149,195-200,932,1084,1158-1165,1194,1207`、`languages/haskell/src/lower.rs:136-141,377,389-390,4072-4079`、`languages/haskell/tests/adr0166.rs:616,632`
- `tett23/emet` `ab32fb548cefaa3ec1a8ba1893c27d8097cccbd9`: `Cargo.toml:14-15`、`src/haskell_import.rs:1737,1753,1791,1801-1808,1826-1833,1862,1921,2541-2543,2739-2743`、`docs/adr/0153-keep-haskell-types-distinct.md:474-481,552`
