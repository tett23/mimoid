# ADR 0166: `HaskellInterface` で Haskell のインスタンスを解き、辞書を作る方法を返す

Status: superseded [{"part":"インスタンスの表のうち、クラスを修飾しない名前で渡す部分と、実装しないことのうち、別々のモジュールの同じ名前のクラスの区別","by":["docs/adr/0180-identify-haskell-classes-by-qualified-name.md"],"kind":"replace"},{"part":"`HaskellInstanceSig` の `head`、`resolve_instance` の引数、「インスタンスを解く関数」の照合と選択の規則、`HaskellDictError` と `HaskellInterface` の定義、不変条件の表の、先に宣言したインスタンスを選ぶ行","by":["docs/adr/0221-support-the-rest-of-ghc2021.md"],"kind":"replace"},{"part":"インスタンスの表と、辞書の渡し方の約束のうち、全てのインスタンスを並べ、その辞書の定義を core に保証する部分","by":["docs/adr/0240-keep-haskell-instance-dictionaries-on-request.md"],"kind":"replace"}]

## 文脈

[ADR 0118](0118-haskell-typeinfo-interface-and-transparent-thunk-bridge.md) の `HaskellInterface` は、Haskell のモジュールの公開関数と公開データ型を、Emet などの呼び出し元に渡す。
公開関数の型は制約（`Eq a =>` など）を含むが、その制約を満たすインスタンスの情報は含まない。
mimoid は制約を辞書（メソッドを並べた値）として関数の引数で渡すので、呼び出し元は、辞書を作れない限り、制約を持つ関数を呼べない。

`tett23/emet ADR 0143`（提案中）は、Emet から制約を持つ Haskell の関数を、Haskell のインスタンスで呼ぶことを決める。
この ADR は、そのために要る情報を mimoid から出す。

## 調査した事項

mimoid `68d88ab` のコードを読んだ。
この ADR のための実行はしていない。

1. `HaskellInterface`（`languages/haskell/src/program.rs:57`）は `module_name`、`exports`、`data_types` だけを持つ。
2. 型推論の結果の `Program`（`languages/haskell/src/infer.rs:141`）は、読み込んだ全てのモジュールの `instances: Vec<InstInfo>` を持つ。`InstInfo`（`languages/haskell/src/types.rs:248`）は、クラス、型変数の数、対象の型、前提の制約、辞書の関数のシンボルを持つ。
3. インスタンスの検索は `find_instance`（`languages/haskell/src/infer.rs:1019`）が行う。対象の型と照合し、前提の制約に型を入れて返す。最初に合ったものを選ぶので、結果は表の順で決まる。重なりの検査は、先に宣言した対象の型が後のものを包含するときだけ `duplicate instance` として拒む（同 4094 行）。`C [Int]` の後の `C [a]` は通る。
4. 辞書は、`dict_expr`（`languages/haskell/src/lower.rs:2185`）が、辞書の関数を、前提の制約の辞書のサンクに適用して作る。上位クラスの辞書は、辞書のフィールドに入っている。
5. 制約を持つ関数は、辞書を `scheme.preds` の順に先頭の引数として受け取る形に下ろされる（同 3921 行から 3928 行）。
6. `main` の無いモジュールでは、`apply_exports`（同 620 行付近から）が、公開関数を `<名前>__inner` に変え、元の名前のラッパーを作る。ラッパーの引数の数は、辞書を含む下ろした関数の引数の数と、辞書を含まない型の引数の数を比べて決める。このため、`same :: Eq a => a -> a -> Bool` を `same = (==)` と引数を書かずに定義すると、下ろした関数の引数は辞書の 1 個、ラッパーの引数は 2 個になり、辞書 1 個と引数 2 個を渡せない。引数の型の一覧も、辞書の分だけずれる。
7. クラスは修飾しない名前で、データ型は `M.Color` のようにモジュールで修飾した名前で、`Int` や `[]` のような組み込みの型は修飾しない名前で記録される。別々のモジュールの同じ名前のクラスは区別されない。

emet では、制約を持つ関数を呼ぶビルドが `E09008: unknown function` で失敗することを、2026-12-22 に確かめた（`tett23/emet ADR 0141` の調査）。

## 実装すること

### インスタンスの表

`HaskellInterface` に、`Program::instances` の全てのインスタンスの表 `instances` を、同じ順で足す。
Haskell のインスタンスは、モジュールの公開の一覧に関係なく見えるので、公開の一覧では絞らない。

### インスタンスを解く関数

`HaskellInterface::resolve_instance` は、クラスの名前と、型変数を含まない Haskell の型を受け取り、辞書を作る木 `HaskellDict` を返す。
クラスは修飾しない名前、データ型は `HaskellDataSig::qualified_name`、型シノニムは展開した形で渡す。
照合は `find_instance` と同じ規則で行い、照合の処理を共有する。
表の先頭から見て、最初に合ったインスタンスを選ぶ。
前提の制約は、`context` の順に、深さ優先で解く。

解けないときのエラーは、次の順で決める。

1. 渡した型が型変数を含むときは、渡した制約を持つ `OpenType` を返す。
2. 前提をたどる深さが 64 を超えたときは、渡した制約を持つ `TooDeep` を返す。前提が元の制約に戻る、または大きくなり続けるインスタンスで、止まらなくなるのを防ぐ。
3. インスタンスが無いときは、最初に解けなかった制約を持つ `NoInstance` を返す。`Eq [M.Color]` を解く途中で `Eq M.Color` が解けなければ、`Eq M.Color` を示す。

### 公開関数のラッパーの引数

`apply_exports` は、引数の数を決めるときに `scheme.preds` の数を足し、引数の型の一覧の先頭に辞書の分を足す。
調査の 6 の `same = (==)` のラッパーは、辞書 1 個と引数 2 個を受け取るようになる。
制約の無い関数のラッパーは変わらない。

### 辞書の渡し方の約束

次の約束を `docs/specifications.md` に書き、外の呼び出し元が使えるものとする。

- 制約を持つ公開関数の `core_symbol` は、`scheme.preds` の順に並べた辞書を先頭に受け取り、その後に、型に現れる全ての引数を受け取る。最も外側の辞書は、値で渡してもサンクに包んで渡してもよい。
- `HaskellDict` の辞書は、`core_symbol` の関数を、`args` の辞書をサンクに包んで適用した値である。`args` が空のときは、引数の無い適用とする。

`HaskellDict` が参照する `core_symbol` は、同じ `HaskellCompileOutput` の `core` に必ず定義がある。

## 実装しないこと

- クラスのメソッドを公開関数として出すこと。
- 外の呼び出し元が作ったインスタンスを受け取ること。
- 別々のモジュールの同じ名前のクラスを区別すること。今の型推論が区別していない。
- 辞書の形（フィールドの並び）を外の約束にすること。呼び出し元は辞書の中を見ない。
- 高階の型（`Functor f` の `f`）のための別の扱い。`resolve_instance` は型構築子も `Ty` として受け取る。

## 型とデータ構造

```rust
// languages/haskell/src/program.rs
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HaskellInstanceSig {
    pub class: String,
    pub module: String,
    pub ngen: u32,
    pub head: Ty,
    pub context: Vec<Pred>,
    pub core_symbol: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HaskellDict {
    pub core_symbol: String,
    pub args: Vec<HaskellDict>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HaskellDictError {
    /// この制約を満たすインスタンスが無い。
    NoInstance(Pred),
    /// 型変数を含む型が渡された。
    OpenType(Pred),
    /// 前提をたどる深さが上限を超えた。
    TooDeep(Pred),
}

pub struct HaskellInterface {
    // 既存のフィールドに加える
    pub instances: Vec<HaskellInstanceSig>,
}

impl HaskellInterface {
    pub fn resolve_instance(&self, class: &str, ty: &Ty) -> Result<HaskellDict, HaskellDictError>;
}
```

`HaskellInterface` のフィールドが増えるため、構造体を直接組み立てるか、全てのフィールドを分解する外のコードは直しが要る。
emet は `src/haskell_import.rs:2672` で分解しているので、版を上げるときに直す。

## 不変条件

- I1: 型変数を含まない型について、`resolve_instance` は、同じモジュールの中で型推論が選ぶインスタンスと同じインスタンスの木を返す。
- I2: 制約を持つ公開関数を、`scheme.preds` の順の `HaskellDict` の辞書で呼んだ結果は、Haskell の中で同じ型で呼んだ結果と同じである。
- I3: インスタンスが無いときは、`context` の順の深さ優先で最初に解けなかった制約を持つ `NoInstance` を返す。
- I4: 型変数を含む型では、クラスの有無によらず、渡した制約を持つ `OpenType` を返す。
- I5: 返した `HaskellDict` の全ての `core_symbol` は、`core` に定義がある。
- I6: 制約を持つ公開関数が無いモジュールの `core` の内容は、この ADR の前後で変わらない。
- I7: `resolve_instance` は、どの入力でも止まる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `Eq Int` | 引数の無い辞書 | I1, I5 |
| `Eq [Int]` | `Eq Int` を引数に持つ辞書 | I1, I5 |
| `Eq (Maybe [Int], Char)` | 二つの引数を持ち、1 番目が入れ子の辞書 | I1 |
| `deriving Eq` の利用者のデータ型 | 導出したインスタンスの辞書 | I1, I5 |
| 利用者のクラスと、別のモジュールで定義したインスタンス | その辞書 | I1 |
| `Functor []` | 引数の無い辞書 | I1 |
| `Ord Int` の辞書で、中で `==` を使う関数を呼ぶ | Haskell の中と同じ結果 | I2 |
| `same = (==)` のように引数を書かずに定義した関数を呼ぶ | Haskell の中と同じ結果 | I2 |
| 2 個の引数のうち 1 個だけを左辺に書いた関数を呼ぶ | Haskell の中と同じ結果 | I2 |
| 制約と `ByteString` の引数を持つ関数を呼ぶ | Haskell の中と同じ結果 | I2 |
| 制約が二つの関数を呼ぶ | Haskell の中と同じ結果 | I2 |
| `C [Int]`、`C [a]` の順に宣言し、`C [Int]` を解く | 先に宣言したインスタンスの辞書 | I1 |
| インスタンスの無い `M.Color` の `Eq [M.Color]` | `NoInstance(Eq M.Color)` | I3 |
| `Eq (M.Color, M.Shape)` で両方のインスタンスが無い | `NoInstance(Eq M.Color)` | I3 |
| 知らないクラスの名前 | `NoInstance` | I3 |
| `Eq [a]`（`a` は `Ty::Gen(0)`） | `OpenType(Eq [a])` | I4 |
| 知らないクラスと `[a]` | `OpenType` | I4 |
| 前提が大きくなり続けるインスタンス | `TooDeep` | I7 |
| 制約を持つ公開関数が無いモジュール | `core` のバイト列が同じ | I6 |

## 受けいれ条件

- A1: `languages/haskell/tests/adr0166.rs` が I1 から I5 と I7 を確かめ、既存の試験が通る。
- A2: `docs/specifications.md` に、辞書の渡し方の約束がある。
- A3: I6 は、実装の PR で、代表のモジュールの `to_binary_bytes()` を実装の前後で一度だけ比べ、結果を PR に書く。ライブラリの変更で値が変わるので、常設の試験にはしない。

## テスト設計

`languages/haskell/tests/adr0166.rs` に次の試験を置く。

- `adr0166_i1_resolve_matches_inference`: 表の型ごとに、その型で関数を呼ぶ Haskell の関数を下ろし、使われた辞書の関数のシンボルと比べる。
- `adr0166_i2_external_call_with_dictionary_matches_haskell`: `HaskellDict` から `FrontendExpr` を組み立てて呼び、wasm32-wasip1 で動かして比べる。
- `adr0166_i3_i4_errors_name_the_failing_predicate`
- `adr0166_i5_dictionary_symbols_are_defined`
- `adr0166_i7_resolution_terminates`

## トレードオフ

呼び出し元に `instances` だけを渡し、解く処理を任せる案もある。
この案では、照合の規則が mimoid と emet の二か所にでき、食い違うと違う辞書を渡してしまう。
辞書の違いは型の検査では見つからず、誤った値になるので、解く処理は mimoid に置く。

制約を持つ公開関数ごとに、使う型の一覧を渡して、mimoid が具体的な型の関数を作る案もある。
辞書の約束を外に出さずに済むが、呼び出し元の型の検査が終わってから Haskell をコンパイルし直すことになる。

## 参考文献

- [ADR 0118](0118-haskell-typeinfo-interface-and-transparent-thunk-bridge.md)
- `tett23/emet ADR 0141`（提案中、`docs/adr/0141-convert-or-reject-haskell-boundary-types.md`）
- `tett23/emet ADR 0143`（提案中、`docs/adr/0143-call-constrained-haskell-functions.md`）
- `tett23/mimoid` `68d88ab`: `languages/haskell/src/program.rs:57,972`、`languages/haskell/src/infer.rs:141,1019,4094`、`languages/haskell/src/types.rs:248`、`languages/haskell/src/lower.rs:620-672,2185,3921-3928`
