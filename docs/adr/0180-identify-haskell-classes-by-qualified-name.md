# ADR 0180: Haskell の型クラスを、宣言したモジュールと名前で区別する

Status: superseded-pending {"changes":[{"part":"`deriving` に書けるクラスを `Prelude` の対応するクラスだけに限る部分のうち、`newtype` の宣言の導出について","by":["docs/adr/0183-support-the-ghc-extensions-of-golem-and-peg-hs.md"],"kind":"replace"}],"depends":["docs/adr/0166-expose-instances-in-haskell-interface.md"]}

## 文脈

mimoid の Haskell フロントエンドは、型クラスを、修飾しない名前だけで区別する。
別々のモジュールが同じ名前の型クラスを宣言すると、一つのクラスとして扱う。
その結果、正しいプログラムを拒むだけでなく、診断なしで別のインスタンスや既定のメソッドを使う。

この誤りは、プログラムが使っていないモジュールからも入る。
emet は、全ての Haskell の依存を一つのプログラムとして mimoid に渡すので、依存を一つ足しただけで、無関係な依存の関数の結果が変わりうる。
emet が、型クラス制約を持つ Haskell の関数を Haskell のインスタンスで呼べるようにするには、この誤りが無いことが要る。

この ADR は、データ型と同じように、型クラスを宣言したモジュールと名前の組で区別する。

## 調査した事項

調査は 2026-12-22 に行った。
GHC は 9.14.1、mimoid は main の `469abcf` である。

### GHC との比較

28 個の小さなプログラムを、GHC と `mimoid-hs` でビルドし、aarch64-apple-darwin で動かした。
次の表の `M` と `N` は、どちらも `class Pretty a` を宣言する。
`N` の `Pretty` には、`M` に無いメソッド `size` がある。
`M` は `Int` のインスタンスと `showM :: Pretty a => a -> String` を、`N` は `Bool` のインスタンスと `showN` を持つ。

7 個は、mimoid が診断なしで受けいれ、GHC と違う結果になった。

| プログラム | GHC | mimoid |
| --- | --- | --- |
| `M` と、`import N ()` を書き、`showM True` を呼ぶ | インスタンスが無い誤り | `N-bool` |
| `M` と `N` が同じ名前の `C` を宣言し、既定のメソッドだけが違う。`fM 1` と `fN True` を出す | `M-default N-default` | `N-default N-default` |
| 上の `N` をどこからも import せず、コマンドの引数に足しただけで、`fM 1` を出す | `M-default` | `N-default` |
| `M` の `Base` にだけ `Int` のインスタンスがあり、`N` の `Base` を上位に持つ `N` の `Sub` のインスタンスを `Int` に書く | 上位のインスタンスが無い誤り | `M-base` |
| `M` と `N` を import し、修飾せずに `instance Pretty Char` と書く | 名前があいまいという誤り | 受けいれる |
| `import M (showM)` とだけ書き、`instance Pretty Char` と書く | クラスがスコープに無い誤り | 受けいれる |
| `Show` を import せずに `deriving (Show)` と書く | クラスがスコープに無い誤り | 受けいれる |

14 個は、GHC が受けいれ、mimoid が拒んだ。

| プログラム | mimoid の誤り |
| --- | --- |
| `M` と `N` の両方に `Pretty Int` がある | `duplicate instance 'Pretty Int'` |
| `M` の `Pretty Char` と、`N` の `Pretty Char` を、別々のモジュールで定義する | `duplicate instance 'Pretty Char'` |
| `M` の `C` のメソッド `f` と、`N` の `C` のメソッド `g` を使う | `internal: 'f' is not a method of 'C'` |
| `Prelude` の `Show` を隠して自分の `Show` を宣言し、`Int` のインスタンスを書く | `duplicate instance 'Show Int'` |
| 上の `Show` と `deriving (P.Show)` を、同じ型に使う | `duplicate instance 'Show T'` |
| `Prelude` の `Show` を隠し、新しい型だけに自分の `Show` を使う | `internal: 'showsPrec' is not a method of 'Show'` |
| 自分の `Monoid` を宣言する | `internal: 'mappend' is not a method of 'Monoid'` |
| 自分の `Num` を、新しい型に使う | `internal: 'negate' is not a method of 'Num'` |
| 自分の `Num` を `Bool` に使い、`Double` のリテラルも使う | 同上 |
| 自分の `Monad` を宣言し、`IO` の `do` を使う | `internal: '>>=' is not a method of 'Monad'` |
| `instance M.Pretty Char` と `instance N.Pretty Char` を、一つのモジュールに書く | 構文の誤り |
| 再公開したクラスに、`instance R.Pretty Char` と書く | 構文の誤り |
| 同じ名前の型 `A.T` と `B.T` のインスタンスを、一つのモジュールに書く | シンボルが重なり、リンクに失敗する |
| 同じクラスの同じ型のインスタンスを二つのモジュールが持ち、どちらも使わない | `duplicate instance 'Pretty Int'` |

残りの 7 個は、受けいれるかどうかと、受けいれたときの結果が一致した。

- `M` だけを import した `showM True`（どちらも拒む）。
- 使う制約に対して、同じクラスの同じ型のインスタンスが二つある（どちらも拒む）。
- 自分の `Show` を `deriving (Show)` に書く（どちらも拒む）。
- 自分の `Pretty` と import した `Pretty` を、修飾せずに使う（どちらも拒む。mimoid は内部の誤りを出す）。
- `Storable` のような、import していない標準ライブラリのクラスと同じ名前のクラスを宣言する。
- `N` を import せず、コマンドの引数に足しただけで、`showM True` を呼ぶ（どちらも拒む）。
- `M.Pretty a` と `N.Pretty b` を制約に書く関数を、インスタンスが重ならない型で使う。

### 原因

原因は、次の所がクラスを名前だけで持つことである。

| 所 | 今の持ち方 |
| --- | --- |
| `TypeEntity::Class`（`languages/haskell/src/infer.rs:122`） | 名前だけ。スコープの表にはあるが、二つの同じ名前のクラスが同じものに見える |
| `Program::classes`（同 `3218`） | 名前から引く表。後に処理したモジュールの宣言が、前の宣言を上書きする |
| `Pred::class`、`ClassInfo::supers`、`InstInfo::class`、`ValKind::Method` | 名前だけ |
| 制約とインスタンスの頭の読み取り（同 `815`、`4043`） | 修飾を `base_of` で捨て、スコープを調べない |
| 型推論の組み込みの処理が使うクラス（同 `955`、`1330`、`1541-1564`、`1648`、`1802`、`2060`、`2332-2359`） | `"Num"` や `"Monad"` のような名前の定数 |
| 下ろしの組み込みの処理が呼ぶメソッド（`languages/haskell/src/lower.rs:2420`、`2566-2610`、`3115`、`3123`、`3140`、`3594-3616`、`4065-4068`） | `self.method("Num", …)` のような名前の定数 |
| 下ろしのインスタンスの比較（同 `2540` の `IsString`、`3136` の `MonadFail`） | 名前の定数と `InstInfo::class` の比較 |
| `deriving`（`languages/haskell/src/derive.rs:262`） | 修飾を捨て、`instance Show T` というソースを作る |
| 辞書のコンストラクタ（`infer.rs:225`、`lower.rs:727`） | `_Dict_<名前>` |

インスタンスのシンボルには、別の原因もある。
シンボルは `<モジュール>__inst_<クラス>_<型>` で（`infer.rs:4076`）、型の名前からも修飾を捨てる。
`A.T` と `B.T` のインスタンスのシンボルが重なるのは、このためである。

文法も、インスタンスの頭に修飾した名前を許さない。
`InstBody` は `ConId` だけを受けとる（`languages/haskell/grammar/Haskell.hpeg:140`）。
Haskell 2010 は、修飾したクラスの名前を許す。

### 標準ライブラリのクラス

mimoid の標準ライブラリは、28 個のクラスを 10 個のモジュールで宣言する。
`Prelude` が `Eq`、`Show`、`Monad` など 19 個を、`Data.String` が `IsString` を、`Control.Applicative` が `Alternative` を宣言する。
宣言の場所は GHC と違う。
例えば GHC の `Eq` は `GHC.Classes` にある。

再公開には抜けがある。
標準ライブラリの全 83 モジュールと 28 個のクラスの組を、機械的に照合した。
GHC の側は、モジュールごとに `import M (C)` を 28 個書いたファイルを型検査し、公開していないという誤りの有無で決めた。
mimoid の側は、型推論が作る公開の表（`ModIface::types`）を出力した。
GHC が公開し、mimoid が公開していない組は、6 モジュールの 8 個である。
逆の組は無い。

| モジュール | 抜けているクラス |
| --- | --- |
| `Control.Monad` | `Functor`、`Monad`、`MonadFail` |
| `Control.Monad.State.Strict` | `MonadIO` |
| `Data.Array` | `Ix` |
| `Data.Array.Unboxed` | `Ix` |
| `GHC.Exts` | `IsString` |
| `Numeric` | `Floating` |

GHC の側のパッケージは、`base` 4.22.0.0、`array` 0.5.8.0、`containers` 0.8、`mtl` 2.3.1、`text` 2.1.3、`bytestring` 0.12.2.0 である。
今は制約の名前のスコープを調べないので、抜けの多くは表に出ない。
例えば、`import qualified Control.Monad as M` と `M.Monad m =>` を書くプログラムは、今の mimoid でも動く。

## 実装すること

### クラスの名前

クラスを、宣言したモジュールと名前をつないだ、修飾した名前で表す。
例えば、`Prelude.Eq`、`Data.String.IsString`、`M.Pretty` である。
形は、データ型の `HaskellDataSig::qualified_name` と同じである。
別のモジュールが再公開しても、名前は変わらない。

次の所を、修飾した名前に変える。

- `TypeEntity::Class`、`Program::classes` のキー、`ClassInfo` の名前と `supers`。
- `Pred::class`、`InstInfo::class`、`ValKind::Method`、`Dict::Super`。
- 公開と再公開の処理で、クラスを引く所。

ソースに書いたクラスの名前は、データ型と同じスコープの表で引く。
制約、上位のクラス、インスタンスの頭、`deriving` の全てに使う。
Haskell では、型とクラスが同じ名前空間に入る。
そのため、型とクラスを分けずに候補を集め、次の順で決める。

- スコープに無い名前は、`unknown class 'Pretty'` の誤りにする。
- 型とクラスを合わせて二つ以上に当たる名前は、`ambiguous class 'Pretty': M.Pretty, N.Pretty` の誤りにする。同じものを別の道から import したときは、一つと数える。
- ただ一つの型に当たる名前は、`'T' is not a class` の誤りにする。

クラスを引くときは、`lookup_type`（`infer.rs:642-658`）の、自分のモジュールの宣言を優先する規則を使わない。
GHC と同じである。
例えば、`A` の `data T` と `B` の `class T a` を両方とも import し、`instance T Int` と書くと、GHC はあいまいという誤りにし、今の mimoid は受けいれる。
型を引くときの規則は変えない。

引数の無い `HasCallStack` は、今と同じく、スコープにあれば制約として扱わずに捨てる（`infer.rs:820-825`）。

インスタンスの頭の文法は、修飾したクラスの名前も受けとるようにする。

### 標準ライブラリの再公開

標準ライブラリの全てのモジュールの公開一覧を GHC と比べ、mimoid が持つクラスの再公開の抜けを、この変更と同じ変更で足す。
足すのは、調査の「標準ライブラリのクラス」の表の 8 個である。
足さないと、スコープの検査が、GHC が受けいれるプログラムを拒む。
`Data.Array` のように、クラスを宣言するモジュールを今は読み込まないモジュールは、import も足す。

### 組み込みの処理が使うクラス

数のリテラル、`do`、範囲の式、文字列のリテラル、数のクラスの既定では、使うクラスを、標準ライブラリの修飾した名前に固定する。
`Prelude.Num`、`Prelude.Fractional`、`Prelude.Eq`、`Prelude.Enum`、`Prelude.Monad`、`Prelude.MonadFail`、`Data.String.IsString` などである。
型推論だけでなく、下ろしのメソッドの呼び出しと、インスタンスの比較も、この名前を使う。
利用者が同じ名前のクラスを宣言しても、リテラルや `do` の意味は変わらない。

`deriving` が作るソースは、クラスを `MimoidDerive.Show` のように、フロントエンドが入れる修飾で書く。
`deriving` に書いた名前は、上の規則でスコープから引き、`Prelude` の対応するクラスのときだけ受けいれる。
ほかのクラスには、今の `deriving Show for 'T' is not supported` と同じ形の誤りを出す。

### インスタンスの重なり

インスタンスの重なりは、修飾したクラスの名前と、型で判定する。
別々のクラスの、同じ型のインスタンスは、重ならない。
同じクラスの同じ型のインスタンスが二つあれば、今と同じく `duplicate instance` の誤りにする。

### シンボル

辞書とインスタンスのシンボルを、次の形に変える。

| 対象 | 今 | 変更後 |
| --- | --- | --- |
| 辞書のコンストラクタ | `_Dict_Show` | `_Dict_Prelude.Show` |
| インスタンス | `Main__inst_Show_T` | `Main__inst_Prelude__Show_Main__T` |
| インスタンスのメソッド | インスタンスのシンボル + `__show` | 同じ形 |
| 既定のメソッド | `Prelude__dm_Show_show` | 重ならなければ変えない。先頭が、クラスを宣言したモジュールである |

インスタンスのシンボルの型にも、修飾した名前を使う。

記号の置き換えの結果、二つのシンボルが同じになることがある。
例えば、`'` は `_p` に変わるので、一つのモジュールの `class C'` と `class C_p` では、既定のメソッドのシンボルが重なりうる。
重なったときは、後のものに、まだ使われていない番号を付ける。
番号は `_2` から順に試し、付けた結果がほかのシンボルと同じになる番号は飛ばす。
この規則は、辞書のコンストラクタ、インスタンス、インスタンスのメソッド、既定のメソッドの全てに当てはめる。

番号を付ける順は、入力の順だけで決める。
モジュールは処理する順、モジュールの中は宣言の順とする。
番号の付かない名前を先に全て確保してから、番号を付ける。
同じ入力からは、いつも同じシンボルができる。

同じ名前のクラスが無いプログラムでも、シンボルとコンストラクタのタグの値は変わる。
コードの形と、実行時の仕事は変わらない。

### 別々にコンパイルした成果物

この変更の前と後の版で作った成果物の間で、辞書とインスタンスのシンボルの互換は保たない。
次の理由で、互換が要る使い方は無い。

- `HaskellDict` が指すシンボルは、[ADR 0166](0166-expose-instances-in-haskell-interface.md) の約束により、同じ `HaskellCompileOutput` の `core` の中だけで使う。
- 辞書の中の並びは、[ADR 0166](0166-expose-instances-in-haskell-interface.md) が約束に含めない。
- emet は、`hs::` の標準ライブラリと `lang = "haskell"` の依存を別々にコンパイルするが、型クラス制約を持つ関数はまだ呼ばない。

公開関数のシンボルと、データ型のコンストラクタの名前とタグは変えない。
そのため、別々にコンパイルしたコードの間で、`Map` のような値を渡す使い方は変わらない。

### `HaskellInterface` の API

[ADR 0166](0166-expose-instances-in-haskell-interface.md) の API の型は変えず、クラスの名前を修飾した名前に変える。

- `HaskellInstanceSig::class`、`HaskellInstanceSig::context`、`HaskellExportSig::scheme` の制約、`HaskellDictError` の制約は、修飾したクラスの名前を持つ。
- `HaskellInstanceSig::module` は、今と同じく、インスタンスを宣言したモジュールである。クラスを宣言したモジュールは、`class` から分かる。
- `resolve_instance` は、修飾したクラスの名前を受けとる。呼び出し元は、公開関数の `scheme.preds` の `class` を、そのまま渡せばよい。
- 修飾しない名前は、`Prelude` のクラスでも、知らないクラスとして扱い、`NoInstance` を返す。型の `Int` のような省略は、クラスには作らない。どのクラスを指すかを、呼び出し元に必ず決めさせるためである。

この変更の後は、名前が重なるクラスを、呼び出し元が見つけて拒む必要が無い。
重なるクラスの一覧（`ambiguous_classes`）は作らない。
ただし、emet がその一覧なしで制約を持つ関数を呼べるのは、固定する mimoid の版がこの変更を含むときだけである。

### 誤りのメッセージ

メッセージのクラスは、`Prelude` のクラスだけを修飾しない名前で、ほかを修飾した名前で示す。
例えば、`no instance for 'Eq T'` と `no instance for 'M.Pretty Bool'` になる。
名前が重なるときだけ修飾する案は、無関係なモジュールを足すとメッセージが変わり、I2 に反するので、採らない。

## 実装しないこと

- 使わない重複したインスタンスを許すこと。GHC は、同じクラスの同じ型のインスタンスが二つのモジュールにあっても、使わなければ誤りにしない。mimoid は、今と同じく常に拒む。黙って一方を選ぶことは無い。
- インスタンスが見える範囲を、import をたどって届くモジュールに限ること。mimoid は、先に処理した全てのモジュールのインスタンスを見る。同じクラスの話なので、この ADR の誤りとは別である。
- 標準ライブラリのクラスを、GHC と同じモジュールに移すこと。API の名前は `Prelude.Eq` になる。
- 同じ名前のデータ型の、メッセージでの表示。
- 複数の引数を持つクラスなど、クラスの機能を広げること。

## 型とデータ構造

```rust
// languages/haskell/src/infer.rs
pub enum TypeEntity {
    // ほかは変えない
    Class {
        /// 宣言したモジュールで修飾した名前。
        qual: String,
    },
}

// languages/haskell/src/types.rs
pub struct Pred {
    /// 宣言したモジュールで修飾したクラスの名前（`Prelude.Eq`）。
    pub class: String,
    pub ty: Ty,
}

pub struct ClassInfo {
    /// 修飾した名前。
    pub name: String,
    pub module: String,
    pub module_sym: String,
    /// 修飾した名前。
    pub supers: Vec<String>,
    // ほかは変えない
}

// languages/haskell/src/program.rs
pub struct HaskellInstanceSig {
    /// 修飾したクラスの名前。
    pub class: String,
    // ほかは変えない
}

impl HaskellInterface {
    /// `class` は、修飾したクラスの名前。
    pub fn resolve_instance(&self, class: &str, ty: &Ty) -> Result<HaskellDict, HaskellDictError>;
}
```

## 不変条件

- I1: 制約は、制約に書いたクラスのインスタンスだけで解く。同じ名前の別のクラスのインスタンス、既定のメソッド、上位のクラスは使わない。
- I2: どのモジュールからも import されないモジュールを、プログラムに足しても、そのモジュールが宣言するクラスによって、ほかのモジュールの結果と診断は変わらない。
- I3: ソースのクラスの名前は、スコープにあるただ一つのクラスを指す。無いときと、二つ以上あるときは誤りにする。
- I4: 利用者が標準ライブラリと同じ名前のクラスを宣言しても、リテラル、`do`、範囲の式、`deriving` の結果は変わらない。
- I5: 一つのプログラムの中で、辞書のコンストラクタ、インスタンス、インスタンスのメソッド、既定のメソッドのシンボルは重ならない。同じ入力からは、いつも同じシンボルができる。
- I6: `resolve_instance` に `scheme.preds` の `class` を渡して得る辞書は、同じ型での Haskell の中の呼び出しが使う辞書と同じである。
- I7: 同じ名前のクラスも、同じ名前の型も無いプログラムでは、出力の mCore は、名前とタグの置き換えを除いて、変更の前と同じである。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `M` と `import N ()` で `showM True` | `no instance for 'M.Pretty Bool'` | I1 |
| `M` と `N` の両方に `Pretty Int` があり、`showM 1` と `showN 1` を出す | `M-int` と `N-int` | I1, I5 |
| 既定のメソッドだけが違う二つの `C` | `M-default` と `N-default` | I1 |
| 上位のクラスの名前だけが同じ | 上位のインスタンスが無い誤り | I1 |
| メソッドの並びが違う二つの `Pretty` を、一つの関数で使う | それぞれのメソッドの結果 | I1 |
| 既定のメソッドだけが違う `N` を、import せずに足す | `M-default` | I2 |
| 二つのクラスを修飾せずに指す `instance Pretty Char` | `ambiguous class` | I3 |
| 自分のクラスと、import したクラスの名前が同じで、修飾しない | `ambiguous class` | I3 |
| `import M (showM)` だけで `instance Pretty Char` | `unknown class` | I3 |
| `Show` を import せずに `deriving (Show)` | `unknown class` | I3 |
| `A` の `data T` と `B` の `class T a` を import し、`instance T Int` と書く | `ambiguous class` | I3 |
| `data T` だけがスコープにあり、`instance T Int` と書く | `'T' is not a class` | I3 |
| `import qualified Control.Monad as M` と `twice :: M.Monad m => m a -> m a` | 受けいれ、GHC と同じ結果 | I3 |
| `Data.Array` だけを import し、`f :: Ix i => i -> i` と書く | 受けいれ、GHC と同じ結果 | I3 |
| `HasCallStack => a` を型に書く | 今と同じ結果 | I3 |
| `instance M.Pretty Char` と `instance N.Pretty Char` を一つのモジュールに書く | それぞれの結果 | I3, I5 |
| 再公開した `R.Pretty` のインスタンスを書き、`M` の関数で使う | インスタンスの結果 | I3 |
| 自分の `Show` を `Int` に定義し、`show 1` と `print 2` を出す | `mine` と `2` | I1, I4 |
| 自分の `Show` と `deriving (P.Show)` を、同じ型に使う | それぞれの結果 | I4, I5 |
| 自分の `Show` を `deriving (Show)` に書く | `deriving` できない誤り | I4 |
| 自分の `Num` を `Bool` に定義し、`2 :: Double` を出す | `2.0` | I4 |
| 自分の `Monad` を宣言し、`IO` の `do` を使う | `do` の結果は変わらない | I4 |
| `A.T` と `B.T` のインスタンスを、一つのモジュールに書く | それぞれの結果 | I5 |
| 一つのモジュールの `class C'` と `class C_p` が、同じ名前のメソッドの既定を持つ | それぞれの既定の結果 | I5 |
| 同じ入力を 2 回コンパイルする | シンボルの一覧が同じ | I5 |
| `resolve_instance("M.Pretty", Int)` と `("N.Pretty", Int)` | 違うシンボルの辞書 | I6 |
| `resolve_instance("Pretty", Int)` と `("Eq", Int)` | `NoInstance` | I6 |
| 同じクラスの同じ型のインスタンスが二つ | `duplicate instance` | I1 |

## 受けいれ条件

- A1: `languages/haskell/tests/adr0180.rs` が I1 から I7 を確かめる。実行する入力は、aarch64-apple-darwin のネイティブと wasm32-wasip1 の両方で動かす。
- A2: 今ある `languages/haskell/tests/` の試験が通る。クラスの名前を渡す [ADR 0166](0166-expose-instances-in-haskell-interface.md) の試験は、修飾した名前に直す。
- A3: `languages/haskell/popular-libs.tsv` の検査で、通るファイルが減らない。減るときは、GHC も拒むものに限り、一覧を実装の PR に書く。
- A4: `docs/specifications.md` の型クラスと `resolve_instance` の節が、修飾した名前を説明する。

## テスト設計

`languages/haskell/tests/adr0180.rs` に次の試験を置く。
期待する値は、調査の GHC の結果である。

- `adr0180_i1_same_named_classes_are_distinct`
- `adr0180_i2_unimported_module_changes_nothing`
- `adr0180_i3_class_names_resolve_in_scope`: 標準ライブラリの再公開は、調査の表の 8 個を全て確かめる。
- `adr0180_i4_builtin_syntax_ignores_user_classes`
- `adr0180_i5_instance_symbols_are_unique`: 出力の関数の名前に重なりが無いことと、実行の結果を確かめる。
- `adr0180_i6_resolve_instance_takes_qualified_class`
- `adr0180_i7_output_is_unchanged_up_to_renaming`: 代表のプログラムの、関数の数、式の木の形、コンストラクタの引数の数を、変更の前に採った値と比べる。

## トレードオフ

スコープに無いクラスを拒むので、今まで通っていたプログラムの一部が通らなくなる。
「標準ライブラリの再公開」の 8 個を足した後は、どれも GHC が拒むプログラムである。
スコープを調べずに、一つしか無い名前だけを許す案は、これを避けられる。
しかし、使っていないモジュールを足すと通らなくなり、I2 に反する。

同じ名前のクラスが二つあるときに、プログラム全体を拒む案は、変更が小さい。
しかし、利用者が別々の依存を組み合わせられなくなる。
依存の中の名前は、組み合わせる側からは直せない。

シンボルを、名前が重なるときだけ修飾する案は、今の出力を保てる。
しかし、モジュールを足すとほかのモジュールのシンボルが変わり、規則も二つになるので、採らない。

## ほかの ADR との関係

[ADR 0166](0166-expose-instances-in-haskell-interface.md) の実装の後に、この ADR を実装する。
[ADR 0166](0166-expose-instances-in-haskell-interface.md) のうち、クラスを修飾しない名前で渡す部分と、同じ名前のクラスの区別を「実装しないこと」に置いた部分を、この ADR が置き換える。
この ADR を採択するとき、[ADR 0166](0166-expose-instances-in-haskell-interface.md) のステータスにこの置き換えを記録する。

型クラス制約を持つ Haskell の関数を emet から呼ぶ変更は、この ADR の実装の後に、emet の別の ADR で決める（`tett23/emet ADR 0153`）。

## 参考文献

- [Haskell 2010 Language Report, 4.3 Type Classes and Overloading](https://www.haskell.org/onlinereport/haskell2010/haskellch4.html#x10-750004.3)
- [Haskell 2010 Language Report, 5.4 Importing and Exporting Instance Declarations](https://www.haskell.org/onlinereport/haskell2010/haskellch5.html)
- [ADR 0049](0049-haskell-base-library-for-peg-runtime.md)
- [ADR 0156](0156-qualify-exported-haskell-fn-symbols.md)
- [ADR 0166](0166-expose-instances-in-haskell-interface.md)
- `tett23/emet ADR 0153`
- `tett23/mimoid` `469abcf`: `languages/haskell/src/infer.rs`、`languages/haskell/src/derive.rs`、`languages/haskell/src/lower.rs`、`languages/haskell/grammar/Haskell.hpeg`
