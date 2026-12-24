# ADR 0253: `unsafeCoerce` を、GHC が認める使いかたで正しく動かし、守れない組を誤りにする

Status: accepted-pending {"depends":["docs/adr/0186-erase-haskell-newtype-constructors.md"]}

## 文脈

mimoid の `unsafeCoerce` は、値をそのまま返すだけで、前後の型を見ない。
mimoid と GHC では値の表しかたが違うので、GHC で動く式が、mimoid では誤った値や不正な番地の読み出しになる。
リリース版の `mimoid-hs` は、`f x = unsafeCoerce x + 1` の `f 5` を、警告も無く `5` と表示する。

golem の全体が使う外部のパッケージと peg-hs は、`unsafeCoerce` を製品のコードで使う。
この ADR は、そこで使われる形を全て正しく動かし、残りのうち前後の型から分かるものをコンパイルの誤りにする。

## 調査した事項

調査は 2026-12-23 に、macOS の aarch64 で行った。
mimoid は、main の `db5027a` に [ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) と [ADR 0175](0175-make-haskell-integer-exact.md) の実装を載せたブランチの `9b16035` で、行番号もこの版のものである。
断りが無ければ、リリース版のネイティブの実行形式の結果である。
GHC は 9.14.1 の `-O0` である。
「mimoid の結果」の表は、`[Any]` と `2^70` を `Int` に変える行を除き、main の `a1430e8` と GHC 9.10.3 でも動かし、同じ結果になった。
ただし、`Any` の一行目は、`Integer`、`Int`、`Double` だけを確かめた。
`via`、`Natural`、`Fix` の行は、この二つの版だけで動かした。

### GHC が認める使いかた

GHC のソースの説明は、正しい使いかたを次の五つとし、ほかは未定義とする（ghc `9c726e1797` の `libraries/ghc-internal/src/GHC/Internal/Unsafe/Coerce.hs:272-315`）。

1. 値を `Any` に変え、使う前に元の型へ戻す。
2. `unsafeCoerce Refl` で、型が等しい証拠を作る。
3. `Typeable` の比較の後に、2 と同じことをする。
4. メソッドが一つのクラスの辞書と、そのメソッドの値を、同じものとして扱う。今後も動く保証は無いとする。
5. `newtype` と中身、または幽霊型の引数だけが違う型の間で変える。

### mimoid の結果

`idd` は、`NOINLINE` を付けた恒等関数である。

| 式 | GHC | mimoid |
| --- | --- | --- |
| `Int`、`Word64`、`Int8`、`Word8`、`Double`、`Float`、`Integer`、`Char`、`String`、データ型、関数を、`Any` にして戻す。端の値と `2^70` を含む | 元の値 | 同じ |
| 上のうち 4 個を `[Any]` に入れて戻す | 元の値 | 同じ |
| `let t = 0 in (unsafeCoerce t :: Int) + 1` | `1` | `0` |
| `f x = unsafeCoerce x + 1`（結果は `Int`）に `f 5` | `6` | `5` |
| `(unsafeCoerce (0 + 1) :: Int) + 1` | `2` | `1` |
| `(unsafeCoerce $ 0 :: Int) + 1` | `1` | `0` |
| `(unsafeCoerce (idd 5 :: Integer) :: Int) + 1` | `6` | `6` |
| `(unsafeCoerce (idd (2 ^ 70) :: Integer) :: Int) + 1` | `2088665185` | `1` |
| `(unsafeCoerce (idd (2 ^ 62) :: Int) :: Integer) + 1` | `4611686018427387905` | 同じ |
| `NOINLINE` の `via x = unsafeCoerce x` を通した、`Int` の `minBound` と `Integer` の `-(2^63)` の間。両方向 | 同じ数 | 違う数 |
| `unsafeCoerce (idd (-1) :: Int) :: Natural`、`unsafeCoerce (idd maxBound :: Word) :: Natural` | どちらも `18446744073709551615` | SIGSEGV（`139`） |
| `unsafeCoerce (idd (2 ^ 64 - 1) :: Natural) :: Word` | `18446744073709551615` | 意味の無い値 |
| `newtype Fix f = Fix (f (Fix f))` の `Fix (Just (Fix Nothing))` を、`Maybe (Maybe ())` に変えて照合する | `Just Nothing` | 一致しない |
| `Int` と `Word`、`[Word]` から `[Int]` | ビットの列が同じ値 | 同じ |
| `(unsafeCoerce (idd (-5) :: Int8) :: Int) + 1` | `252` | `-4` |
| `(unsafeCoerce (idd 4609434218613702656 :: Word64) :: Double) + 1` | `2.5` | SIGSEGV（`139`） |
| 利用者の `newtype N = N Int` と `Int` を変えるプログラム | 元の値 | SIGSEGV（`139`） |
| `newtype Wr w m a = Wr (w -> m (a, w))` を、中の関数に変えて呼ぶ | `(1,3)` | 異常終了（`138`） |
| `data P = P Int Int` を `data Q = Q Int Int` に変えて表示する | `Q 1 2` | SIGSEGV（`139`） |
| 4 の形。`newtype Gift a r = Gift (Given a => r)` を `a -> r` に変える | `6` | `no instance for 'Main.Given Int'` |

`2^70` と `Int8` の行の GHC の値は、箱の中の番地や使わないビットを読んだもので、意味は無い。

### 誤る理由

**`Integer` と `Int`**: mimoid は、型が分かる場所で、`Int` を生の 64 ビットで、`Integer` を印の付いた 63 ビットの即値か箱で持つ。
型が分からない場所では、どちらも同じ形の即値か箱にし、使う場所で戻す。
`unsafeCoerce` の下ろしは、引数の式をそのまま返す（`languages/haskell/src/lower.rs:2520`）。
最適化が前後をつなぐと、`Integer` の値が、変換を通らずに `Int` の計算へ届く。
デバッグ版では、検査が `SmallInt BinOp Add received raw arg` で止める（`crates/mimoid-ir/src/mssa/mod.rs:359`）。
リリース版には、この検査が無い。

直に書いた `unsafeCoerce 0` だけは、書き換えできるセルを通して避けている（`languages/haskell/src/lower.rs:2805-2819`）。
`Any` を通す往復が正しいのは、前後の型が同じで、値の形も同じだからである。

**`newtype`**: 今は、中身と別のセルを作る。
[ADR 0186](0186-erase-haskell-newtype-constructors.md) が、中身と同じ表しかたにする。

**データ型**: 構築子の印は名前から作るので、構造が同じ二つの型でも、印が違う。

**辞書**: 辞書は、上位のクラスの辞書とメソッドを並べたセルである。
メソッドが一つでも、メソッドの値とは違う。

`Data.Coerce` の `coerce` も、`unsafeCoerce` をそのまま呼ぶ（`languages/haskell/lib/Data/Coerce.hs:7`）。

### 使われかた

golem（`d28157602`）、peg-hs（`758ba17`）と、golem の全体が固定する 157 パッケージのソースから、`unsafeCoerce` と `unsafeCoerce#` を呼ぶ行を数えた。
試験、ベンチマーク、例と、取り込み、公開の一覧、コメント、文字列の中は除いた。
分けかたは、行と、その関数の型を読んで決めた。
条件付きコンパイルで、今の GHC では使わない行も含む。

| 形 | 行 | 使うもの |
| --- | --- | --- |
| A: `Any` か、型を隠した値にして、元の型へ戻す | 28 | peg-hs 8、lsp-types 10、row-types 5、some 5 |
| B: `newtype` と中身、幽霊型の引数、それらを引数に持つ型と関数 | 31 | aeson 2、base-orphans 4、constraints 3、row-types 8、semigroupoids 8、transformers-compat 1、unliftio 1、vector 4 |
| C: 型の等しさや制約の証拠（`Refl`、`GEQ`、`Dict`） | 27 | row-types 21、constraints 2、crypton 2、lsp-types 2 |
| D: メソッドが一つのクラスの辞書 | 11 | constraints 7、reflection 4 |
| E: `ByteArray#` と `MutableByteArray#`、`Array#` と `MutableArray#`、`State# s` の `s` | 25 | primitive 15、basement 3、memory 3、attoparsec 2、mod 1、random 1 |
| F: 詰め物の `()` と、ポインターの比較のための変換 | 6 | peg-hs 3、cborg 1、primitive 1、unordered-containers 1 |
| G: 構造が同じ別のデータ型 | 1 | constraints 1（`Dict` から `Dict1`） |

合わせて 129 行で、peg-hs が 11 行、20 個のパッケージが 118 行である。
golem は `unsafeCoerce` を使わず、`coerce` を 1 か所で使う（golem-test-support の `Watchdog.hs:74`。幽霊型の引数を変える）。

数の型どうしを直に変える行は無い。
A と B の中で、型変数に数の型が入ることはある。

## 実装すること

### 1. 前後の型で分ける

`unsafeCoerce`、`unsafeCoerce#`、`coerce` を使う場所ごとに、前後の型を推論の結果から取り出す。
数のリテラルの型は、既定の型が決まった後のものを使う。
型シノニムを開き、`newtype` を中身に置き換えてから、上から順に当てはめる。
ただし、前後が同じ `newtype` の構築子なら、開く前に引数を 3 で比べ、合えば値をそのまま返す。
`newtype Fix f = Fix (f (Fix f))` のように自分を含む `newtype` では、比べている途中の型の対がもう一度現れたら、合うとする。
こうしないと、開く処理が終わらない。
mimoid の `Natural` は `Integer` の `newtype` だが（`languages/haskell/lib/Numeric/Natural.hs:11`）、GHC では別の型なので、開かずに `Natural` として扱う。

| 前後の型 | `unsafeCoerce`、`unsafeCoerce#` | `coerce` |
| --- | --- | --- |
| どちらかが `Any`、型変数、開けない型族 | 境を通す（2） | 境を通す |
| 同じ型構築子。引数は 3 で比べる | 値をそのまま返す | 値をそのまま返す |
| `ByteArray#` と `MutableByteArray# s`、`Array#` と `MutableArray# s`、`SmallArray#` と `SmallMutableArray# s` | 値をそのまま返す | 誤り |
| どちらかが `()` | 境を通す | 誤り |
| `Int`、`Int64`、`Word`、`Word64` の間 | ビットの列を変えずに返す | 誤り |
| 上の四つと、`Integer`、`Natural` の間 | 変換する（4） | 誤り |
| `Integer` と `Natural` の間 | 値をそのまま返す | 誤り |
| 制約の付いた値と関数（D の形） | 変換する（5） | 誤り |
| 構造が同じデータ型（G の形） | 変換する（6） | 誤り |
| ほか | 誤り | 誤り |

関数の型は、引数と結果をそれぞれ 3 で比べる。

誤りは、使った場所の行と列を付けて、次の文面にする。

```text
unsafeCoerce from 'Double' to 'Word64' is not supported: the two types are represented differently
```

`Double` と `Word64`、`Float` と `Word32` の間では、`castDoubleToWord64` などの名前を文面に足す。
これらの関数は、[ADR 0181](0181-match-ghc-floating-point-functions.md) が足す。

`unsafeCoerce` を別の名前に束縛したり、関数の引数に渡したりしたときは、その場所の型で決める。
変換が要る形では、変換をする関数を渡す。

標準ライブラリのモジュールには、この検査を当てはめない。
そこは、mimoid の値の表しかたを知って書いているからである。

### 2. 型の分からない所の境

境は、引数を型の分からない形にしてから渡し、結果の型を分からないものとする演算である。
使う場所が、結果を自分の型の形に戻す。

中間表現の組み込みに、引数が一つの `__reinterpret` を足す。
最適化は、境の前の型を後へ伝えず、境を消さず、定数を越えさせない。
最適化が終わった後の下ろしでは、値の写しになり、命令を増やさない。
値を読まず、止まらないので、使わない境は消してよい。

これで、`f x = unsafeCoerce x + 1` の `f 5` は `6` になる。
今の、書き換えできるセルを使う特別な扱いは消す。

試作では、`__reinterpret` の代わりに、今のセルの扱いを、直に書いた全ての `unsafeCoerce` に広げた。
「mimoid の結果」の表の `t`、`f 5`、`0 + 1` の三つは、GHC と同じ値になった。
使わない引数も評価しなかった。
`unsafeCoerce $ 0` は `0` のままだった。
関数の値として渡す場所を、この試作が変えていないためである。
`__reinterpret` そのものは、まだ動かしていない。

型変数を通すと、実行するまで前後の型が分からない。
元と違う型へ戻す場合は、GHC と同じく未定義である。
ただし、63 ビットに収まる `Integer` と `Int` は、境でも形が同じなので、GHC と同じ値になる。
`-(2^62)` から `2^62 - 1` の外の値は、一致しない。
`2^62`、`2^63 - 1`、`-(2^62) - 1`、`-(2^63)` を `NOINLINE` の関数で変えると、GHC では元と等しく、mimoid では、少なくとも片方の向きで等しくならなかった。

### 3. 型の引数の比べかた

同じ型構築子の引数は、次のとおり比べる。

- 型変数、`Any`、`()` は、どれとも合う。
- `newtype` を中身に置き換えて、同じ型なら合う。
- `Int`、`Int64`、`Word`、`Word64` は、互いに合う。
- 宣言の中で値に使わない引数（幽霊型）と、種が `Type` でない引数は、比べない。制約の引数も比べない。
- ほかは合わず、誤りにする。`[Integer]` から `[Int]` がこれに当たる。

`[Integer]` の要素を変えるには、リストを作り直す必要がある。
使うものが無いので、変換は足さない。

### 4. `Integer` との変換

`Integer` と `Natural` から 64 ビットの型へは、下位の 64 ビットを取る。
`Integer` への逆の変換は、`Word` からでも、`Int` として読んだ値を `Integer` にする。
`Natural` への逆の変換は、`Int` からでも、`Word` として読んだ値を `Natural` にする。
GHC と同じ値になるのは、`Integer` では `Int` に、`Natural` では `Word` に収まる範囲である。
それを超える値は、GHC では番地の読み出しになり、合わせる意味が無い。

`unsafeCoerce 0 :: Int` は、リテラルが `Integer` に決まるので、この行に当たる。

### 5. 辞書の変換

前の型が、`newtype` を開くと `C t => s` の形で、後の型が `u -> v` の形のときに当てはめる。
`C` は、メソッドが一つで、上位のクラスを持たないクラスとする。
`u` をメソッドの型と、`v` を `s` と、3 の決まりで比べる。

変換した値は、引数をメソッドに持つ辞書を作り、前の値に渡す関数である。

```haskell
-- k :: C t => s
\m -> k (C の辞書。メソッドは m)
```

メソッドの型が `forall` を持つときは、`forall` を外して比べる。
メソッドが自分の制約を持つクラスは、対象にしない。

constraints の 7 行は、`KnownNat`、`KnownSymbol`、`KnownChar` を使う。
三つのクラスは、GHC と同じく、`SNat n`、`SSymbol s`、`SChar c` を返す一つのメソッドを持つ形にする。
`SNat` などは、`Natural`、`String`、`Char` の `newtype` とする。

### 6. 構造が同じデータ型の変換

構築子の数が同じで、同じ順の構築子どうしのフィールドの数が等しく、フィールドの型が 3 の決まりで合うときに当てはめる。
変換は、前の構築子を後の構築子に付け替える。
値を使うときに一段だけ行い、フィールドの中には入らない。

フィールドに制約を持つ構築子では、制約の辞書も一つのフィールドとして数える。
`forall a. Dict (p a)` から `Dict1 p` への変換は、辞書を一つ持つ構築子どうしとして扱う。

### 7. 文書

[仕様](../specifications.md)の `Unsafe.Coerce` の説明を、1 の表に置き換える。

## 前の ADR との関係

- [ADR 0049](0049-haskell-base-library-for-peg-runtime.md) は `unsafeCoerce` を恒等の関数にし、[ADR 0120](0120-peghs-0136-parser-compilation.md) は `unsafeCoerce#` を恒等変換にした。この二つを、1 の表に置き換える。
- [ADR 0186](0186-erase-haskell-newtype-constructors.md) に依存する。採択のときのステータスの `depends` に書く。`newtype` と中身が同じ値でなければ、B の形は動かない。
- 0186 は、`coerce` の実装を変えず、表しかたの違う型への `coerce` を受け付けて、誤った値になるとした。この部分を、コンパイルの誤りに置き換える。
- A から G の形は、[ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md) と [ADR 0221](0221-support-the-rest-of-ghc2021.md) の拡張を使う。拡張が無い間は、その形の試験を書けない。

## 実装しないこと

- `Coercible` の制約の検査。GHC が誤りにする `[Int]` から `[Word]` への `coerce` は、3 の決まりで合うので受け付ける。前後の型に型変数が残る `coerce` は、今と同じく受け付ける。構築子が見えない `newtype` の検査もしない。
- `Double` と `Word64` のような、数の間のビットの読み替え。
- 幅の狭い整数、`Char` と、ほかの数の間の変換。
- `GHC.Magic.Dict` の `withDict`。
- 辞書の表しかたの変更。
- 実行時に、値の型を確かめること。

## 型とデータ構造

```rust
// languages/haskell/src/infer.rs
/// `unsafeCoerce`、`unsafeCoerce#`、`coerce` を使う場所の、前後の型。
pub struct CoerceUse { pub from: Ty, pub to: Ty }
// TypeInfo に加える
pub coercions: HashMap<Key, CoerceUse>,

// languages/haskell/src/lower.rs
enum CoercePlan {
    Same,                         // 値をそのまま返す
    Boundary,                     // __reinterpret
    ExactToRaw,
    RawToExact,
    WithDict { class: String },
    Retag { from: String, to: String },
}

fn plan_coerce(&self, u: &CoerceUse) -> Result<CoercePlan, String>;

// crates/mimoid-ir/src/builtins/backend.rs の BACKEND_BUILTINS に加える
("__reinterpret", 1),
```

`BuiltinCall` を使うので、`mcore-ir` のバイナリ形式は変わらない。

## 不変条件

- I1: `Any` か型変数を通して元の型へ戻した値は、元の値に等しい。
- I2: `newtype` と中身、幽霊型の引数だけが違う型の間で変えた値は、GHC と同じに動く。
- I3: `Int` に収まる `Integer` と、64 ビットの整数の間の変換は、前後の型が分かれば、GHC と同じ値になる。型変数を通すと、`-(2^62)` から `2^62 - 1` までの値で、GHC と同じになる。
- I4: 5 の変換で渡した値が、クラスのメソッドの値になる。
- I5: 1 の表の「ほか」の組は、コンパイルの誤りになる。
- I6: 使わない `unsafeCoerce` の引数は、評価しない。
- I7: `unsafeCoerce` と `coerce` を含むプログラムは、デバッグ版の mSSA の検査を通る。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 「mimoid の結果」の表の、`Any` の二行 | 元の値 | I1 |
| `let t = 0 in (unsafeCoerce t :: Int) + 1` | `1` | I3、I7 |
| `f x = unsafeCoerce x + 1` に `f 5` | `6` | I3、I7 |
| `(unsafeCoerce (0 + 1) :: Int) + 1`、`(unsafeCoerce $ 0 :: Int) + 1` | `2`、`1` | I3、I7 |
| `Int` の `minBound`、`2^62`、`maxBound` から `Integer` へ | 同じ数 | I3 |
| `Word` の `maxBound` から `Int` へ、`Integer` へ | どちらも `-1` | I3 |
| `Int` の `-1` と `Word` の `maxBound` から `Natural` へ、`Natural` の `2^64 - 1` から `Word` へ | どれも `18446744073709551615` | I3 |
| 型変数を通した、`-(2^62)` と `2^62 - 1` の、`Int` と `Integer` の間 | 同じ数 | I3 |
| `Fix (Just (Fix Nothing))` を `Maybe (Maybe ())` へ | `Just Nothing` | I2 |
| `N 4` と `Int`、`[N]` と `[Int]`、`Wr` と中の関数 | 元の値 | I2 |
| `Gift` の形に `5` を渡し、`given + 1` を求める | `6` | I4 |
| `P 1 2` を `Q` に変えて表示する | `Q 1 2` | I2 |
| `Word64` から `Double`、`Int8` から `Int`、`[Integer]` から `[Int]`、`Int -> Int` から `Bool` | 誤り | I5 |
| `coerce (1 :: Integer) :: Int` | 誤り | I5 |
| `const 1 (unsafeCoerce undefined :: Int)` | `1` | I6 |

## 受けいれ条件

- A1: 上の表の入力が、ネイティブと wasm32-wasip1 で期待と一致する。リリース版とデバッグ版の両方で確かめる。
- A2: 「使われかた」の 129 行を、パッケージと形の組ごとに小さなプログラムへ写し、全てが GHC と同じ出力になる。同じ型の組を使う行は、一つのプログラムにまとめてよい。どの行をどのプログラムが確かめるかを、試験のファイルに表で書く。
- A3: 129 行のうち、GHC 9.14 でコンパイルされる行の型を `plan_coerce` に渡し、どれも誤りにならない。
- A4: peg-hs の `packages/peg-runtime` を使う今の試験が通る。
- A5: 既存の Haskell の試験が通る。

A2 は、パッケージそのものをビルドしない。
パッケージには、ほかの ADR を待つ機能も要るからである。
使う拡張がまだ無い形は、その ADR の実装の後に試験を足し、全ての形がそろうまで、この ADR の実装は終わらない。

## テスト設計

試験は `languages/haskell/tests/adr0253.rs` に置く。

| 試験 | 確かめること |
| --- | --- |
| `adr0253_i1_round_trip_through_any` | A の形。型ごとに端の値を使う |
| `adr0253_i2_newtypes_and_phantoms` | B、C、E、G の形 |
| `adr0253_i3_integers` | I3。型が分かる場合と、`NOINLINE` の関数を通す場合 |
| `adr0253_i4_single_method_dictionary` | D の形。constraints と reflection の使いかた |
| `adr0253_i5_rejects_other_pairs` | I5。文面と行と列 |
| `adr0253_i6_stays_lazy` | I6 |
| `adr0253_a2_package_forms` | A2 |

I7 は、試験がデバッグ版で動くことで確かめる。
`__reinterpret` を最適化が越えないことは、`crates/mimoid-ir/tests/adr0253.rs` で、中間表現から直に確かめる。

## トレードオフ

この節の案は、どれも動かしていない。
採った案も、2 の試作のほかは動かしていない。

### 全ての使用を、境だけで済ませる案

型を調べずに、いつも `__reinterpret` を使えば、変更は小さい。
`Integer` と `Int` の四つの誤りは直る見込みである。
しかし、`Word64` から `Double` は今と同じく不正な番地を読み、D と G の形は動かない。
`newtype` を変えるだけの `coerce` でも、`Int` を型の分からない形にする費用がかかる。

### GHC で未定義の組を、全て誤りにする案

`Integer` から `Int` も未定義なので、誤りにできる。
しかし、`unsafeCoerce 0 :: Int` は、GHC でいつも期待どおりに動く。
変換の費用は小さく、型変数を通すと同じ値になるので、受け付ける。

### 未定義の組も、GHC の値に合わせる案

`Double` と `Word64` は、変換を足せば GHC の値に合わせられる。
使うものが無く、同じことをする関数があるので、誤りにして、その関数を示す。
`Int8` から `Int` の値は、GHC でも意味が無い。

### 辞書を、メソッドの値と同じ形にする案

GHC と同じ形にすれば、D の変換は要らない。
しかし、全てのクラスの辞書の作りかたと読みかたに、メソッドが一つの場合の分岐が入る。
11 行のために、広い範囲を変えることになる。

### 型変数が残る場所

型変数を通した誤った変換は、今と同じく見つけられない。
見つけるには、値に型の印を持たせる必要があり、全てのプログラムが遅くなる。

## 参考文献

- GHC、`GHC.Internal.Unsafe.Coerce` のソース（`9c726e1797`）。https://github.com/ghc/ghc/blob/9c726e1797/libraries/ghc-internal/src/GHC/Internal/Unsafe/Coerce.hs
