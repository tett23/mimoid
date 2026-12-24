# ADR 0186: Haskell の newtype の構築子を、値を包まない恒等の変換にする

Status: superseded-pending {"depends":["docs/adr/0190-check-the-type-of-haskell-exceptions.md"],"changes":[{"part":"「`coerce`」の節の、`coerce` の実装を変えず、表現の違う型への `coerce` を受け付けること","by":["docs/adr/0253-give-unsafe-coerce-a-defined-meaning.md"],"kind":"replace"},{"part":"「表現」のうち、`Ptr` と `ByteArray` の判定を `is_newtype` に置き換える決定","by":["docs/adr/0271-evaluate-values-matched-by-haskell-unit-and-boxed-patterns.md"],"kind":"replace"}]}

## 文脈

Haskell の `newtype` は、もとの型と同じ表現を持つ新しい型を作る。
構築子は実行時に何もせず、パターンで分けても値を求めない。

mimoid の Haskell フロントエンドは、`newtype` の構築子を、`data` の構築子と同じように、値を一つ持つセルにする。
このため、二つの不具合が起きる。

- `coerce` を使うプログラムが、SIGSEGV で止まる。
- `newtype` のパターンが、GHC では求めない値を求め、プログラムを止める。

この ADR は、`newtype` の値の表現を、もとの型の値と同じにすると決める。
[ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md)の `deriving newtype` は、この ADR が無くても実装できる。

## 調査した事項

調べた版は、mimoid `469abcf` と GHC 9.10.3 である。
調査は 2026-12-22 に、macOS の aarch64 で行った。

### 不具合

次のプログラムを、GHC と mimoid で動かした。

| プログラム | GHC | mimoid |
| --- | --- | --- |
| `newtype N = N Int` で、`coerce (3 :: Int) :: N` と `coerce [N 1, N 2] :: [Int]` を表示する | `N 3`、`[1,2]` | 終了コード 139（SIGSEGV） |
| `f (N _) = 1` に、`error "forced"` を渡して表示する | `1` | 終了コード 133 |

golem では、試験の道具 `Golem.TestSupport.Watchdog` が `coerce` を使う。
golem の製品と peg-hs は使わない。

### 原因

二つの不具合の原因は同じである。

`Data.Coerce` の `coerce` は `unsafeCoerce` で、値をそのまま返す（`languages/haskell/lib/Data/Coerce.hs`）。
これは、`newtype` の値ともとの値の表現が同じなら正しい。
しかし、下ろしの `ctor`（`languages/haskell/src/lower.rs:1921`）は、`newtype` を区別せず、タグを持つセルの構築子を返す。
その結果、`Int` の値を `N` のセルとして読み、誤った番地を読む。

パターンの照合も、同じ `ctor` の結果を使う。
セルの構築子の照合は、先に値を求める（`lower.rs:3543` から）。
このため、`N _` の照合が、引数を求める。

構築子の情報 `CtorInfo`（`languages/haskell/src/infer.rs:98`）は、宣言が `newtype` かを持たない。

### 今ある恒等の構築子

下ろしは、値を包まない構築子 `Ctor::Identity` をすでに持つ。
`IO`、`I#`、`W#`、`Ptr`、`ByteArray` だけに、名前を見て使う（`lower.rs:1931-1935`）。
このうち `IO`、`Ptr`、`ByteArray` は `newtype` である。
標準ライブラリのほかの `newtype`、たとえば `ST`、`STRef`、`Down`、`Data.Semigroup` の型はセルになる。

### 試作

`CtorInfo` に宣言の種類を足し、全ての `newtype` を `Ctor::Identity` にした。
フィールドの選択とレコードの更新も、値をそのまま使うように変えた。
同じ試作には、[ADR 0187](0187-call-local-haskell-functions-directly.md)の変更も入れた。

| 見たもの | 結果 |
| --- | --- |
| 上の二つのプログラム | GHC と一致した |
| レコードの構築、更新、選択、`Show` の導出、`map N`、`coerce` した `Map`、再帰する `Fix`、利用者の状態モナド、`case` での照合を含むプログラム | 標準出力が GHC と一致した |
| `N undefined` を `seq` で求める式 | GHC と同じく例外で止まった |
| mimoid-hs の既存の試験 | 28 ファイルのうち `adr0118` から `adr0136` までの 15 ファイルを終えた。通ったのは、途中で止めた `adr0137` の分を含めて 60 個、失敗は 1 個である。残りは動かしていない |

失敗した `adr0124_a2_emet_parser_benchmark` は、コンパイルの時間が 30 秒を超えると失敗する試験である。
負荷の高い機械で動かしたので、61.8 秒かかった。
同じソースのコンパイルの CPU 時間は、変更の前が 2.49 秒、試作が 2.46 秒で、差は見られなかった。

## 実装すること

### 表現

全ての `newtype` の構築子を、下ろしで `Ctor::Identity` にする。
標準ライブラリの `newtype` も同じである。

- 構築子の適用は、引数をそのまま返す。
  引数の値は求めない。
- 構築子を関数として使うときは、恒等の関数を渡す。
- パターン `N p` の照合は、同じ値と `p` の照合である。
  `N _` と `N x` は、値を求めない。
- フィールドの選択は、値を求めて返す。
- レコードの更新は、新しいフィールドの値になる。
- `seq` は、中の値を求める。

`CtorInfo` に `is_newtype` を足し、名前を見る判定のうち `IO`、`Ptr`、`ByteArray` の分をこれに置き換える。
`I#` と `W#` は、推論器が組み込みで定める構築子で、`newtype` の宣言が無いので、今の判定を残す。

### `coerce`

`coerce` の実装は変えない。
表現がそろうので、今の `unsafeCoerce` で正しくなる。

`coerce` の型は、今も `a -> b` である。
GHC の `Coercible` の検査はしない。
表現の違う型への `coerce` は、GHC では型の誤りになるが、mimoid では受け付けて誤った値になる。
この違いは仕様書に書く。

### `HaskellInterface`

`HaskellDataSig` に `is_newtype` を足す。
`newtype` の構築子の値を作るか読む呼び出し元は、セルを作らず、中の値をそのまま使う。

`tett23/emet ADR 0153`では、Emet は Haskell の値を変換せず、mimoid と同じ表現で直接に作り、照合する。
今の mimoid に合わせ、`newtype` もタグとフィールドを持つ値として扱う。
この ADR を含む版に上げるときは、Emet は、`is_newtype` の構築子を恒等とし、照合で値を求めないようにする。
Emet は mimoid を決まったリビジョンで参照するので、この変更だけでは壊れない。

### 閉包の循環を外す仕組みとの関係

[ADR 0129](0129-reclaim-runst-and-closure-heap-in-mcor.md) は、互いに参照し合う局所の閉包を、持ち上げて循環を無くすと決めた。
この仕組みは、素の閉包のほかに、`newtype` のセルに包んだ閉包を `NewtypeClosure` として見分ける（`crates/mimoid-ir/src/mcore/thunk.rs:1021`）。
この変更の後は、`ST` や `State` などの `newtype` の値は、素の閉包になる。
素の閉包の循環も、同じ仕組みがすでに扱う。
`NewtypeClosure` の分岐は残す。
フィールドが一つの `data` の値も、この形になるからである。

包みが無くなると、循環の組の形が変わる。
0129 の I2 のとおり、メモリーが戻ることを、受けいれ条件 A4 で確かめる。

### 実装の順序

この ADR は、例外の型を調べる [ADR 0190](0190-check-the-type-of-haskell-exceptions.md)の後に実装する。
今の `fromException` は、例外の型を調べず、`unsafeCoerce` で読み替える（`languages/haskell/lib/Control/Exception.hs:45`）。
違う型の例外を捕まえたとき、今は、`newtype` のセルを読む所で止まることがある。
包みを無くすと、止まらずに、別の型の値を誤って読むことがある。

### 仕様書

`docs/specifications.md` に、`newtype` の表現、`coerce` の範囲、`HaskellDataSig` の欄を書く。

## 実装しないこと

- `Coercible` のクラスと、その検査。
- `deriving newtype` と、元の型のメソッドを使うこと。
  [ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md) で決める。
- 構築子が一つでフィールドが一つの `data` を、包まない表現にすること。
- ほかの言語の同じ形の型を変えること。
- Emet の変更。

## 型とデータ構造

```rust
// languages/haskell/src/infer.rs
pub struct CtorInfo {
    // The current fields, and:
    /// The declaration is a `newtype`: the constructor has no representation.
    pub is_newtype: bool,
}

// languages/haskell/src/program.rs
pub struct HaskellDataSig {
    // The current fields, and:
    /// Values are those of the constructor's only field, without a cell.
    pub is_newtype: bool,
}
```

## CLI の呼び出しとヘルプ

変わらない。

## 不変条件

- I1: `newtype N = N T` のどの値 `x` でも、`N x` の実行時の表現は、`x` の表現と同じである。
- I2: `N p` の照合が値を求めるのは、`p` の照合が値を求めるときだけである。
- I3: `coerce` で `N` と `T`、およびそれを引数に持つ同じ型の構築子の間を往復した値は、元の値に等しい。
- I4: `newtype` の宣言を `data` に変えても結果が同じになる、値を余分に求めないプログラムでは、この変更の前と後の結果が等しい。
- I5: 実行を終えて全ての値を落とした後のヒープの使用量は、この変更の前より増えない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `f (N _) = 1` に `error "x"` | `1` | I2 |
| `f (N x) = 1` に `error "x"` | `1` | I2 |
| `f (N 0) = 1` に `error "x"` | 例外 | I2 |
| `case error "x" of N _ -> 1` | `1` | I2 |
| `seq (N (error "x")) 1` | 例外 | I1 |
| `data D = D Int` で `f (D _) = 1` に `error "x"` | 例外 | I2 |
| `coerce (3 :: Int) :: N` | `N 3` | I3 |
| `coerce [N 1, N 2] :: [Int]` | `[1,2]` | I3 |
| `coerce []` | `[]` | I3 |
| `newtype` を包む `newtype` への `coerce` | 元の値 | I3 |
| 自分を引数に取る `newtype Fix f` | 深さ 100,000 の値を畳める（試作で確かめたのは深さ 2 まで） | I1, I5 |
| 関数を持つ `newtype`（状態モナド） | 前と同じ | I4 |
| `x {unN = 6}` | `N 6` | I4 |
| 負の値の `showsPrec 11 (N (-1))` | `(N (-1))` | I4 |

## 受けいれ条件

- A1: 不変条件の表の全ての入力が、aarch64-apple-darwin と wasm32-wasip1 で期待のとおりになる。
- A2: 既存の試験が通る。
- A3: `scripts/check-peg-runtime-mcor.sh` が通り、peg-runtime を使う今の計測の時間が、変更の前の 1.05 倍以下である。
  これは実装のときに一度だけ確かめる条件で、続けて守る予算にはしない。

- A4: `newtype` に包んだ `ST` の局所の再帰と、peg-runtime の解析を動かし、結果を `__mimoid_drop` で落とした後の `__mimoid_heap_in_use()` が、動かす前と等しい（[ADR 0129](0129-reclaim-runst-and-closure-heap-in-mcor.md) の I2）。

## テスト設計

`languages/haskell/tests/adr0186.rs` に置く。
期待する値は、GHC 9.10.3 の出力を定数として書く。

- `adr0186_i1_seq_forces_the_field`
- `adr0186_i2_newtype_patterns_do_not_force`
- `adr0186_i3_coerce_round_trips`
- `adr0186_i4_records_shows_and_monads_are_unchanged`
- `adr0186_i5_dropping_nested_newtypes_leaves_no_heap`

## トレードオフ

### `coerce` だけを直す案

`coerce` を、型に応じてセルを付け外しする関数にする案がある。
`Map` や利用者の型の中の値も変換するには、型ごとに写す関数を作る必要があり、時間も値の大きさに比例する。
パターンが値を求める不具合も残る。

### 照合だけを直す案

`N p` の照合で、値を求めるのを遅らせる案がある。
パターンの不具合は直るが、`coerce` は直らない。

### この案の費用

Emet の変更が、次に mimoid の版を上げるときに要る。
`Ctor::Identity` は値の型を持たないので、中間表現の出力を読むときに、`newtype` の名前が見えなくなる。
代わりに、`newtype` ごとのセルの割り当てが無くなる。
速さへの効果は計っていない。

## 参考文献

- [Haskell 2010 Report: 4.2.3 Datatype Renamings](https://www.haskell.org/onlinereport/haskell2010/haskellch4.html)
- [Data.Coerce](https://hackage.haskell.org/package/base-4.20.2.0/docs/Data-Coerce.html)
