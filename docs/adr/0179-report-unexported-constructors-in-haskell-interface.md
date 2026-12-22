# ADR 0179: `HaskellInterface` で、公開していないコンストラクタの有無を伝える

Status: accepted-pending

## 文脈

Haskell のモジュールは、データ型のコンストラクタの一部だけを公開できる。
次のモジュールは、型 `T` とコンストラクタ `A` だけを公開する。

```haskell
module M (T(A), mk, code) where
data T = Z Int | A Int | B Int
```

[ADR 0118](0118-haskell-typeinfo-interface-and-transparent-thunk-bridge.md) の `HaskellInterface` は、このデータ型を、コンストラクタが `A` だけの型として呼び出し元に渡す。
公開していないコンストラクタがあることは伝えない。
このため、呼び出し元は、`data T = A Int` と区別できない。

その結果、Emet では、漏れのある `case` が診断なしで誤った値を返す。
`tett23/emet ADR 0153`（`accepted-pending`）は、Haskell の値を変換せずに渡すと決めたので、`B` の値を `A` の値に作り変える誤りは、その実装で無くなる。
漏れを知らせる検査は残り、`tett23/emet ADR 0151` が決める。
この ADR は、その検査に要る情報を mimoid から出す。

## 調査した事項

コードは mimoid `993e4b2` を読んだ。
下の二つの誤りの箇所は、main の `0731243` でも同じである（`languages/haskell/src/program.rs:1126`）。
実行は、`993e4b2` を使う emet の main（`89b53e9`）で、2026-12-23 に行った。
この版の emet は、`tett23/emet ADR 0153` の実装を含まず、境界で値を変換する。

### 一部だけ公開した型

上の `M` を import した Emet のプログラムの結果は、次のとおりである。
`mk 0` は `B 0` を返し、`code (B n)` は `300 + n` を返す。

| 式 | 正しい結果 | aarch64-apple-darwin | wasm32-wasip1 |
| --- | --- | --- | --- |
| `case mk 0 of { A n -> 7 }` | 網羅していないという診断 | 診断なしで `0` | 診断なしで `0` |
| Emet の関数を通して `code (mk 0)` | `300` | SIGSEGV | `200` |

2 行目は、`tett23/emet ADR 0153` の実装で直ると推測する。
1 行目は残る。
mimoid の側の原因は、次の二つである。

1. `HaskellDataSig`（`languages/haskell/src/program.rs:48`）は `name`、`qualified_name`、`arity`、`constructors` だけを持つ。
2. `build_haskell_interface`（同 `972` 行から）は、型の全てのコンストラクタの名前を `iface.ctors` で引き、見つからない名前を `filter_map` で捨てる。

一方、必要な情報は mimoid の中にある。
`TypeEntity::Data` の `ctors`（`languages/haskell/src/infer.rs`）は、宣言の全てのコンストラクタの名前を、宣言の順に持つ。
公開の一覧を処理するときも、この一覧は絞られない。

### 同じ名前のコンストラクタの取り違え

`build_haskell_interface` には、別の誤りもある。
`iface.ctors` をコンストラクタの名前だけで引き、そのコンストラクタがどの型のものかを確かめない。
次の `M` は、`X` の `T` をコンストラクタなしで、`Y` の `U` をコンストラクタと共に公開する。

```haskell
module X (T, mkT, codeT) where
data T = A Int | C Int
mkT n = C n
codeT (A n) = 100 + n
codeT (C n) = 200 + n

module Y (U(..), mkU) where
data U = N | A Bool Int
mkU n = A True n

module M (T, mkT, codeT, U(..), mkU) where
import X
import Y
```

このとき、`T` の `constructors` に、`U` の `A` が入る。
`T` と `U` を import した Emet のプログラムの結果は、次のとおりである。

| 式 | 正しい結果 | aarch64-apple-darwin | wasm32-wasip1 |
| --- | --- | --- | --- |
| Emet の関数を通して `codeT (mkT 5)` | `205` | SIGSEGV | `100` |
| `case mkU 5 of { N -> 0; A b n -> n }` | `5` | `0` | `6442450943` |

`tett23/emet ADR 0153` の後は、1 行目の値は変換されないので正しくなると推測する。
しかし、呼び出し元が `T` のコンストラクタとして `U` の `A` を受け取ることは変わらない。
同じ名前の `A` が二つの型に登録されるので、2 行目のパターンの型を取り違えうる（推測）。
`CtorInfo` は型の修飾名 `type_name` を持つので、照合に使える。

## 実装すること

### 宣言の全てのコンストラクタの名前

`HaskellDataSig` に `declared_constructors` を足す。
この一覧は、公開しているかに関わらず、宣言の全てのコンストラクタの名前を、宣言の順に持つ。
`TypeEntity::Data` の `ctors` を、そのまま入れる。

公開していないコンストラクタの有無は、`has_hidden_constructors` で調べる。
このメソッドは、`declared_constructors` に、`constructors` に無い名前があるときに真を返す。

`constructors` は、今と同じく、公開したコンストラクタだけを持つ。
公開していないコンストラクタの引数の数、フィールドの名前、型は、渡さない。

### 型の照合

`build_haskell_interface` は、`iface.ctors` から引いたコンストラクタのうち、`type_name` が型の `qual` と等しいものだけを `constructors` に入れる。

宣言から作るコンストラクタの `type_name` は、型の `qual` から作るので、この照合で落ちない（`languages/haskell/src/infer.rs:3640`）。
標準ライブラリの宣言にコンストラクタを書かず、型推論器がコンストラクタを直接足す型もある。
`GHC.Exts` の `I#` と `W#`、`Data.ByteString.Internal` の `BS` である（同 `3111-3180`）。
これらは `TypeEntity::Data` の `ctors` に無いので、今と同じく、`constructors` にも `declared_constructors` にも入らない。

### `GADTSyntax` と存在型の宣言

[ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md) は、`data S where` の形と存在型の宣言を読めるようにする。
今の `TypeEntity::Data` の `ctors` は、構文規則 `ConDef` のコンストラクタだけから作る（`languages/haskell/src/infer.rs:3405-3416`）。
`where` の形を別の構文規則で読むなら、そのコンストラクタも、宣言の順に `ctors` へ入れる。
この ADR と [ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md) のうち、後に実装するほうが、この二つの形でも I1 から I4 が成り立つことを試験で確かめる。

### 呼び出し元の約束

次の約束を `docs/specifications.md` に書く。

- `declared_constructors` にあって `constructors` に無い名前は、内部の情報である。呼び出し元は、その名前を使うコードを書かせてはならない。
- 一つの型が、いくつものモジュールから違う一覧で公開されていても、`declared_constructors` は同じである。呼び出し元は、`qualified_name` が等しい型の `constructors` を合わせ、`declared_constructors` の順に並べてよい。
- `declared_constructors` が空でも、値の無い型とは限らない。`Int` と `ByteString` の宣言にも、コンストラクタが無い。

## 実装しないこと

- 公開していないコンストラクタの引数の数と型を渡すこと。呼び出し元が中身を読めるようになり、公開を絞った意味が失われる。
- Haskell のソースの検査や、生成するコードの変更。Haskell のモジュールどうしの import では、公開の範囲は今も正しく扱われる。
- Haskell のほかのフロントエンドの境界。同じ問題があるかは調べていない。
- 型推論器が直接足すコンストラクタ（`BS` など）を、`declared_constructors` に入れること。

## 型とデータ構造

```rust
// languages/haskell/src/program.rs
pub struct HaskellDataSig {
    pub name: String,
    pub qualified_name: String,
    pub arity: usize,
    pub constructors: Vec<HaskellCtorSig>,
    /// Names of all constructors in the declaration, exported or not, in declaration order.
    pub declared_constructors: Vec<String>,
}

impl HaskellDataSig {
    pub fn has_hidden_constructors(&self) -> bool;
}
```

## 不変条件

- I1: 同じ `qualified_name` を持つ `HaskellDataSig` の `declared_constructors` は、どのモジュールの `HaskellInterface` でも、宣言のコンストラクタの名前の一覧に等しい。
- I2: `constructors` の名前の並びは、`declared_constructors` から、そのモジュールが公開していない名前を除いたものに等しい。
- I3: `constructors` の各コンストラクタの型の結果は、`qualified_name` の型である。
- I4: `has_hidden_constructors` は、モジュールが公開していないコンストラクタが一つ以上あるときだけ真である。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `T(..)` を公開 | `constructors` は `Z`、`A`、`B`。`has_hidden_constructors` は偽 | I2, I4 |
| 公開の一覧が無いモジュール | 同じ | I2, I4 |
| `T(A)` を公開 | `constructors` は `A`、`declared_constructors` は `Z`、`A`、`B`。真 | I1, I2, I4 |
| `T(B, Z)` を公開 | `constructors` は `Z`、`B` の順。真 | I2, I4 |
| `T` だけを公開 | `constructors` は空。真 | I2, I4 |
| コンストラクタの無い `data V` を公開 | どちらの一覧も空。偽 | I2, I4 |
| `Prelude` の `Int` | どちらの一覧も空。偽 | I2, I4 |
| `T(..)` を持つモジュールから import し、`T(A)` として再び公開 | `T(A)` の行と同じ | I1, I2 |
| 調査の `M`（`T` と `U(..)`） | `T` の `constructors` は空、`U` は `N`、`A` | I2, I3 |
| `newtype W = W Int` を `W` だけで公開 | `constructors` は空。真 | I2, I4 |

## 受けいれ条件

- A1: 不変条件の表の全ての入力が、期待のとおりになる。
- A2: `BASE_LIBRARY` の全てのモジュールの `HaskellInterface` で、I2 と I3 が成り立つ。変更の前にあった正しいコンストラクタが、型の照合で落ちない。
- A3: 既存の試験が通る。

## テスト設計

`languages/haskell/tests/` に、次の試験を置く。

- `adr0179_i1_i2_i4_exports_and_declared_constructors`: 表の公開の形ごとに、`HaskellInterface` を定数と比べる。
- `adr0179_i3_same_constructor_name_in_two_types`: 調査の `X`、`Y`、`M` を使う。
- `adr0179_a2_base_library_constructors_belong_to_their_types`: 全ての標準ライブラリのモジュールで、I2 と I3 を確かめる。

## トレードオフ

公開していないコンストラクタの有無だけを真偽の値で渡す案もある。
この案は、内部の名前を呼び出し元に見せない。
しかし、`A` だけを公開するモジュールと `B` だけを公開するモジュールの両方を呼び出し元が読むと、二つを合わせても隠れたコンストラクタが残るかを判定できない。
コンストラクタの並びも決まらない。
このため、名前の一覧を渡し、名前を見せないことは呼び出し元の約束にする。

公開していないコンストラクタの型まで渡す案もある。
値を変換する呼び出し元なら、全ての値を変換できるようになる。
`tett23/emet ADR 0153` の後の Emet は値を変換しないので、この情報を使わない。
呼び出し元の検査の結果が、公開していないフィールドの型で変わりうるので、この案は採らない。

`HaskellDataSig` は公開の構造体なので、フィールドを足すと、構造体を直接作るコードのコンパイルが通らなくなる。

## 参考文献

- [ADR 0118](0118-haskell-typeinfo-interface-and-transparent-thunk-bridge.md)
- [ADR 0166](0166-expose-instances-in-haskell-interface.md)
- [ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md)
- `tett23/emet ADR 0151`、`tett23/emet ADR 0153`（`accepted-pending`）
- Haskell 2010 Language Report、5.2 節「Export Lists」: <https://www.haskell.org/onlinereport/haskell2010/haskellch5.html>
- `tett23/mimoid` `993e4b2`: `languages/haskell/src/program.rs:48-53,972-1024`、`languages/haskell/src/infer.rs:95-117,3405-3416,4640-4720`
