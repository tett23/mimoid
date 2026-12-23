# ADR 0184: Haskell の foreign import と foreign export を、生成した C を通してつなぐ

Status: superseded-pending {"changes":[{"part":"「公開した関数」の、呼び返しを許すスレッドの決まりに、記録の置き場所を足すこと","by":["docs/adr/0216-run-haskell-threads-and-processes.md"],"kind":"supplement"}],"depends":["docs/adr/0173-make-haskell-fixed-width-integers-distinct-types.md","docs/adr/0183-support-the-ghc-extensions-of-golem-and-peg-hs.md"]}

## 文脈

mimoid の Haskell フロントエンドで、golem と peg-hs のソースを変えずに動かすことを目指す。
golem は、フォントの読み込み、Emet の実行、プラグインの実行、ファイルのロックに C の関数を使う。
peg-hs は、C と wasm の側から呼べる関数を公開する。
どちらも、`ForeignFunctionInterface` と `CApiFFI` の構文で書いている。

mimoid は `foreign` の宣言を読まない。
この ADR は、`foreign import` と `foreign export` の範囲と、C とのつなぎかたを決める。
ほかの拡張は [ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md) で、拡張の指定の渡しかたは [ADR 0189](0189-tell-the-haskell-frontend-which-extensions-are-on.md) で決める。

## 調査した事項

調べた版は、mimoid `469abcf`、golem `22a95e26a`、peg-hs `3d6b7f2`、GHC 9.10.3 である。
golem が固定する peg-hs は祖先の `14cf6ae` だが、`packages/` と `wasm/` にある `foreign` の宣言は、二つの版で一字も違わない。

### 宣言の形

golem と peg-hs の、試験のほかのモジュールにある `foreign` の宣言は、次の 92 個である。
数には、golem の試験の道具 `Golem.TestSupport.Watchdog` の 5 個も入る。

| 宣言 | 数 |
| --- | ---: |
| `foreign import capi unsafe "H.h F"` | 39 |
| `foreign import capi unsafe "H.h &F"` | 2 |
| `foreign import capi safe "H.h F"` | 10 |
| `foreign import ccall safe "F"` | 21 |
| `foreign import ccall unsafe "F"` | 1 |
| `foreign import ccall safe "&F"` | 3 |
| `foreign export ccall "F"` | 13 |
| `foreign export ccall`（名前を省く） | 3 |

Haskell の関数から関数ポインターを作る `"wrapper"` と、関数ポインターを呼ぶ `"dynamic"` は無い。

型は、`Ptr`、`FunPtr`、`ConstPtr`、`StablePtr`、`CString`、`CWString`、`CInt`、`CUInt`、`CLong`、`CULLong`、`CSize`、`CUIntPtr`、`CDouble`、`CFloat`、`Word8` から `Word64`、`Int32`、`Int64` である。

`Golem.Emet.Embed` は、公開した Haskell の関数の番地を `"&golem_emet_hs_parse"` などで取り、C の側に渡す。
C の側は、Haskell が呼んだ C の関数の中から、その関数を呼び返す。

golem の製品の 348 モジュールのうち、`foreign` の宣言を持つのは 7 個で、import をたどって依存するものを合わせると 43 個である。
peg-runtime は使わない。

### 今の mimoid

`foreign import` と `foreign export` は、構文の誤りになる。

mimoid には、外の関数を呼ぶ仕組みがすでにある。
フロントエンドが `host_effects` に関数を宣言し、`HostCall` で呼ぶと、ネイティブのコードは、登録された振り分けの関数を、番号と 64 ビットの整数の配列で呼ぶ（[ADR 0144](0144-separate-host-call-from-algebraic-effects.md)）。
`mimoid-hs` は、実行ファイルを作るとき、振り分けの関数を書いた C の `shim.c` を作り、`cc` でリンクする（`languages/common/src/cli.rs:53`）。

`Foreign.Ptr`、`Foreign.Storable`、`Foreign.Marshal`、`GHC.ForeignPtr` は一部がある（[ADR 0132](0132-support-ghc-io-and-cbor-direct-for-parser-speedup.md)）。
`Foreign.C.*`、`Foreign.StablePtr`、`FunPtr` は無い。
`Ptr` は、C の番地ではなく、管理されたバイト列と位置の組である（`languages/haskell/lib/GHC/Exts.hs:87`）。

`HostCall` の途中で、ホストの側から mimoid の関数を呼び返せるかは、確かめていない。
[ADR 0140](0140-standalone-native-host-dispatch-bs-io-and-lib-api.md) は、ホストの側から割り当て器を呼び返すことを避けている。

## 実装すること

### 生成した C を通す

宣言ごとに、値の受け渡しを行う C の関数を生成し、C のコンパイラに型の変換を任せる。
mimoid が C の呼び出し規約と型の大きさを自分で持たないためである。

`foreign import` では、`host_effects` に関数を一つ宣言し、`HostCall` で呼ぶ。
生成した C の振り分けの関数が、その番号の枝で、引数を C の型に戻して C の関数を呼ぶ。

| Haskell の型 | 64 ビットの整数での渡しかた |
| --- | --- |
| 符号つきの整数の型 | 符号を保って広げる |
| 符号なしの整数の型 | 0 で広げる |
| `CDouble`、`Double` | ビット列をそのまま写す |
| `CFloat`、`Float` | 32 ビットのビット列を写し、上位を 0 にする |
| `Ptr`、`FunPtr`、`ConstPtr`、`StablePtr` | 番地か番号を写す |
| `Bool` | `0` か `1` |

結果の型が `()` なら、返した値を捨てる。
`newtype` は、中の型が表の型になるまで外す。
表に無い型を使う宣言は、誤りにする。

`IO` を返さない宣言は、値が要るときに一度だけ呼ぶ式にする。

`capi` の宣言では、生成した C が、書かれたヘッダーを `#include` し、その名前を式として使う。
このため、C のマクロも呼べる。
`"H.h value F"` の形は、名前の値を読む。

`ccall` の宣言では、Haskell の型から C の原型を作る。
`ccall` の名前を省いたときは、Haskell の名前を使う。

`"&F"` と `"H.h &F"` の宣言は、C の関数か変数の番地を返す値にする。
`capi` の形では、ヘッダーを `#include` した C の中で番地を取る。

生成する C は、Haskell のモジュールごとに、次の三つのファイルに分ける。

- `capi` の宣言の C。
  書かれたヘッダーを `#include` する。
- `ccall` の宣言の C。
  `<stdint.h>` と `<stddef.h>` だけを `#include` し、原型を自分で書く。
- 公開した関数の C。
  同じく、原型を自分で書く。

一つの C に混ぜると、Haskell の型から作った原型が、ヘッダーの原型と衝突することがある。
たとえば `const char *` の引数を、`CString` からは `char *` と書く。
標準の `shim.c` とも、別のファイルにする。

C の関数が戻った直後に、`errno` をスレッドごとの場所に写す。
`getErrno` は、この写しを返す。
この間に mimoid の実行時が C の関数を呼び、`errno` を変えても、結果に出ないようにするためである。

`safe`、`unsafe`、`interruptible` は、同じに扱う。
どれでも、C の側から Haskell の関数を呼び返してよい。

### C の番地と、Haskell の配列

今の `Ptr` は、C の番地ではない。
`GHC.Exts` の `Addr#` は、mimoid が管理するバイト列、ポインターを入れる別の配列、位置の三つの組である（[ADR 0132](0132-support-ghc-io-and-cbor-direct-for-parser-speedup.md)）。
`mallocBytes` は管理されたバイト列を作り、`free` は何もしない。
この形のままでは、C が返した番地を表せない。

`Addr#` の三つの組は変えず、読みかたを二つに分ける。

- 生の番地: バイト列の長さが 0 である。
  位置が、C の番地そのものである。
  バイト列には、共有の空のバイト列 `emptyBytes#` を使う。
- 管理された番地: それ以外である。
  C に渡す番地は、バイト列の中身の先頭の番地に、位置を足したものである。

`nullPtr` は、今も空のバイト列と位置 `0` の組なので、生の番地 `0` になり、C の `NULL` と一致する。
`plusPtr` は、どちらでも位置に足すだけである。
`minusPtr`、`==`、`compare` は、C に渡す番地で計算する。

`peek` と `poke` などの読み書きは、生の番地なら C のメモリーを、管理された番地ならバイト列を読み書きする。
ポインターの値の読み書きでは、バイト列とポインターの配列の両方に書く。
読むときは、バイト列にある番地が、ポインターの配列にある値の番地と等しければその値を、違えば生の番地を返す。
C が `Ptr (Ptr a)` の先に書いた番地を読めるようにするためである。

割り当ての関数は、次のように分ける。

| 関数 | 作るもの |
| --- | --- |
| `malloc`、`mallocBytes`、`mallocArray`、`newArray`、`newCString`、`realloc` | C の `malloc` の生の番地 |
| `alloca`、`allocaBytes`、`allocaArray`、`with`、`withArray`、`withCString` | 管理されたバイト列 |
| `mallocForeignPtr`、`mallocForeignPtrBytes`、`ByteString` の中身 | 管理されたバイト列 |

長さで見分けるのは、二つのバイト列が同じものかを比べる演算が、ライブラリに無いからである。
このため、管理された番地には、長さ 0 のバイト列を使わない。
次の三つは、大きさが 0 でも、長さ 1 のバイト列を使う。

- `alloca` の仲間
- `mallocForeignPtr` と `mallocForeignPtrBytes`
- 空の `ByteString` を渡す `unsafeUseAsCStringLen` と `unsafeUseAsCString`。
  空の `ByteString` の表現は変えず、渡すときに長さ 1 のバイト列を作る。

こうしなければ、空の `ByteString` の番地が `NULL` になる。
`NULL` を誤りとして扱う C の関数は、空の入力を拒むことになる。

`malloc` の仲間を C の関数にするのは、Haskell が割り当てた番地を C が解放するからである。
`Golem.Emet.Embed` は、呼び返しの中で `mallocBytes` の番地を C に渡し、C がそれを `free` で解放する。
`free` は、生の番地には C の `free` を呼び、管理された番地には何もしない。
`finalizerFree` も同じである。

生の番地から `ByteString` を作るときは、中身を写す。
mimoid の `ByteString` は、管理されたバイト列だけを持てるからである。
`unsafePackCStringLen` も写すので、GHC と違い、後で C のメモリーを変えても値は変わらない。
`unsafePackMallocCStringLen` は、写した後すぐに、元の領域を C の `free` で解放する。
GHC では、`ByteString` が使われなくなったときに解放する。
領域の持ち主が `ByteString` に移る関数なので、呼び出し元は解放しない。

この読みかたの分岐は、`foreign` の宣言を持つモジュールがプログラムに一つでもあるときだけ入れる。
標準ライブラリを、そのときだけ有効になる `CPP` の名前 `MIMOID_FFI` で切り替える。
`foreign` の宣言が無いプログラムは、今のライブラリをそのまま使う。
peg-runtime だけのプログラムの速さを変えないためである。

### C に渡した番地が使える間

管理された番地は、そのバイト列への参照がある間だけ有効である。
次の間は、参照を保つ。

- 引数の `Ptr` が指すバイト列は、C の関数が戻るまで。
- `alloca`、`withArray`、`withCString`、`withForeignPtr`、`unsafeUseAsCStringLen` などに渡した動作の中では、その動作が終わるまで。
  動作が例外で終わるときも同じである。

動作の本体が `Ptr` を C に渡した後で使わなくても、参照を先に手放してはならない。
下ろしでは、`keepAlive#` と同じ仕組みで、動作の後に参照を使う。

C が、関数から戻った後も番地を持ち続けてよいのは、`malloc` の仲間が返した番地と、`StablePtr` だけである。
この決まりは、GHC と同じである。

### 公開した関数

`foreign export ccall "F" f :: T` では、`F` という名前の C の関数を生成する。
その関数は、引数を上の表で渡し、mimoid が公開した `f` の入り口を呼び、結果を C の型で返す。
結果が `IO` なら、動作を実行する。

C の関数の中から呼び返したときの振る舞いは、次のように決める。

- 外側の計算の値と、参照の数を壊さない。
- 呼び返した関数が、捕まえない例外を投げれば、プログラムを止める。
  C の関数を飛ばして外側に伝えることはしない。
  GHC 9.10.3 も、公開した関数の `error` で、診断を出して終了コード 1 で止まった。
- 呼び返しは、`HostCall` を始めたのと同じスレッドからだけ許す。
  ほかのスレッドからの呼び返しは、診断を出して止める。

### ビルドの入力

`mimoid-hs` に、次のオプションを足す。

- `--c-source <ファイル>`: C のソースを、生成した C と一緒にコンパイルする。
- `--c-include <ディレクトリ>`: ヘッダーを探す場所を足す。
- `--link-arg <引数>`: リンクのときに `cc` にそのまま渡す。
  `-lemet` や `-framework` に使う。

実行ファイル（`--emit exe`）では、`mimoid-hs` が、生成した C と、渡された C をコンパイルしてリンクする。
共有ライブラリ（`--emit sharedlib`）も同じにする。

静的ライブラリ、オブジェクト、`mcor` では、`mimoid-hs` はリンクをしない。
生成した C を、出力の隣のディレクトリ `<出力>.ffi/` に書く。
API では、`HaskellCompileOutput` の `ffi` で、生成した C の本文と、宣言の一覧を返す。
宣言が無ければ、ファイルを書かず、`ffi` は空にする。

### 対象

ネイティブの対象だけで支える。
Windows の対象でも、同じ C を生成する。
ただし、受けいれ条件は macOS と Linux で確かめ、Windows での実行は確かめない。
golem の Windows 用の宣言は 3 個で、`Golem.Driver` の `#if defined(mingw32_HOST_OS)` の中にある。
`wasm32-*` で、`foreign` の宣言を持つモジュールをコンパイルすると、誤りにする。
wasm では、C のコンパイラと標準の C ライブラリを別に用意する必要があるためである。

クロスコンパイルでは、環境変数 `CC` で対象の C のコンパイラを指定する。
これは今の `shim.c` と同じである。

### 標準ライブラリ

次を足すか、足りない関数を補う。

- `Foreign.C.Types`、`Foreign.C.String`、`Foreign.C.Error`、`Foreign.C.ConstPtr`
- `Foreign.Ptr` の `FunPtr`、`nullFunPtr`、`castFunPtr`
- `Foreign.ForeignPtr` の `newForeignPtr`、`withForeignPtr`、`finalizeForeignPtr`
- `Foreign.StablePtr`
- `GHC.Foreign` の `withCString`、`peekCString` など、文字の符号化を引数に取る関数のうち、golem が使うもの
- `Foreign.Marshal.Alloc`、`Foreign.Marshal.Array`、`Foreign.Marshal.Utils` のうち、golem と peg-hs が使う関数
- `Foreign.Storable` の、上の表の全ての型のインスタンス

`Foreign.C.Types` の型は、[ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) の固定幅の整数の `newtype` にする。
`CLong` など、対象によって幅が違う型は、[ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md) の `target` で幅を決める。

`newForeignPtr` に渡した後始末の関数は、`finalizeForeignPtr` を呼んだときか、プログラムの終わりに一度だけ呼ぶ。
値が使われなくなった時点では呼ばない。
GHC では、値が使われなくなった後のいつかに呼ぶ。

`StablePtr` は、`freeStablePtr` を呼ぶまで値を保つ。

### 誤りの文面

| 誤り | 文面 |
| --- | --- |
| `"wrapper"`、`"dynamic"`、`prim`、`javascript` | `foreign import "wrapper" is not supported (ADR 0184)` |
| 渡せない型 | `foreign import c_open: type Text cannot be passed to C (ADR 0184)` |
| wasm の対象 | `foreign import c_open: C functions are not supported for wasm32-wasip1 (ADR 0184)` |
| 同じ名前の `foreign export` が二つ | `foreign export golem_emet_hs_parse is defined twice` |

C のコンパイラの誤りは、今と同じく、そのまま出して失敗にする。

### 仕様書

`docs/specifications.md` に、宣言の範囲、型の表、オプション、呼び返しの決まりを書く。

## 実装しないこと

- `"wrapper"` と `"dynamic"`。
  golem と peg-hs の製品は使わない。
- `prim` と `javascript`。
  GHC の実行時の内部と、JavaScript の対象に固有である。
- wasm の対象。
  golem-wasm と peg-hs の wasm の入り口は、この ADR では動かない。
- cabal の `c-sources` や `extra-libraries` を読むこと。
  [ADR 0189](0189-tell-the-haskell-frontend-which-extensions-are-on.md) と同じく、呼び出し元が渡す。
- 値が使われなくなった時点での後始末。
- `Foreign.*` のうち、使われていない関数。
- Emet の依存の取り込みで FFI を許すこと。
  今の Emet は、C の関数の呼び出しを含むモジュールを拒む（`tett23/emet ADR 0103`）。
  許すかは Emet が決める。

## 型とデータ構造

```rust
// languages/haskell/src/ffi.rs
pub struct HaskellFfi {
    /// The C translation units to compile and link with the artifact, with their names.
    pub c_sources: Vec<(String, String)>,
    pub imports: Vec<ForeignImport>,
    pub exports: Vec<ForeignExport>,
}

pub struct ForeignImport {
    /// The name in `host_effects`.
    pub op: String,
    pub entity: ForeignEntity,
    pub params: Vec<CAbiType>,
    pub result: Option<CAbiType>,
}

pub enum ForeignEntity {
    Call { name: String },
    CapiCall { header: Option<String>, name: String },
    CapiValue { header: Option<String>, name: String },
    Address { header: Option<String>, name: String },
}

pub struct ForeignExport {
    pub c_name: String,
    pub core_symbol: String,
    pub params: Vec<CAbiType>,
    pub result: Option<CAbiType>,
}

/// C types as spelled in the generated source, e.g. `size_t` or `const char *`.
pub struct CAbiType {
    pub spelling: String,
    pub class: CAbiClass,
}

pub enum CAbiClass { Signed, Unsigned, Float32, Float64, Pointer, Bool }
```

`HaskellCompileOutput` に `ffi: Option<HaskellFfi>` を足す。

## CLI の呼び出しとヘルプ

```
mimoid-hs Main.hs Golem/Font.hs -o main \
  --c-source cbits/golem/golem_font.c --c-include cbits/golem --link-arg -lsofel_capi
```

`mimoid-hs --help` に、次の三行を足す。

```
  --c-source <file>     compile this C file and link it (native exe and sharedlib)
  --c-include <dir>     search this directory for the headers of C files and capi imports
  --link-arg <arg>      pass this argument to the C linker
```

## 不変条件

- I1: 表の全ての型の全ての値は、Haskell から C に渡し、C がそのまま返すと、元の値に等しい。
- I2: `IO` の宣言は、動作を実行した回数だけ、実行した順に C の関数を呼ぶ。
- I3: `IO` でない宣言は、同じサンクについて、C の関数を高々一度呼ぶ。
- I4: C の関数の中から公開した関数を呼び返しても、外側の計算の結果は変わらない。
- I5: 公開した関数の捕まえない例外は、プログラムを 0 でない終了コードで止める。
- I6: 登録した後始末の関数は、`ForeignPtr` ごとにちょうど一度呼ばれる。
- I7: `foreign` の宣言が無いプログラムの出力は、この変更の前とバイト単位で等しい。
- I8: 支えない宣言を含むソースは、コンパイルに成功しない。
- I9: C が返した番地を、Haskell が受け取り、C に渡し直すと、同じ番地である。
- I10: C に渡した管理されたバイト列は、上で決めた間、解放も再利用もされず、番地も変わらない。
- I11: 同じ番地への `poke` と C の読み出し、C の書き込みと `peek` は、同じ値を見る。
- I12: `getErrno` は、最後に戻った C の関数の直後の `errno` を返す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `Int32` の `-1` と最小の値 | 同じ値 | I1 |
| `Word64` の最大の値 | 同じ値 | I1 |
| `CSize` の `0` | `0` | I1 |
| `CDouble` の `-0.0`、NaN、無限大 | 同じビット列 | I1 |
| `CFloat` の最小の非正規化数 | 同じビット列 | I1 |
| `nullPtr`、`nullFunPtr` | `NULL` | I1 |
| 引数が 0 個の関数、9 個の関数 | 正しい結果 | I1, I2 |
| 同じ `IO` の動作を 3 回実行 | 3 回呼ぶ | I2 |
| `IO` でない宣言の値を 2 回使う | 1 回呼ぶ | I3 |
| `IO` でない宣言の値を使わない | 呼ばない | I3 |
| C が、公開した関数を 1,000 回呼び返す | 外側の結果が正しい | I4 |
| 呼び返した関数が、さらに C の関数を呼ぶ | 外側の結果が正しい | I4 |
| 呼び返した関数が `error` を投げる | 0 でない終了コード | I5 |
| `finalizeForeignPtr` を呼んでから終わる | 1 回だけ呼ぶ | I6 |
| `finalizeForeignPtr` を呼ばずに終わる | 1 回だけ呼ぶ | I6 |
| `foreign` の宣言が無い | 同じバイト列 | I7 |
| C の `malloc` の番地に `plusPtr` で足して C に渡す | 足した番地 | I9 |
| C が返した `NULL` と `nullPtr` の比較 | 等しい | I9 |
| `mallocBytes 0` | `NULL` か、`free` に渡せる番地 | I9 |
| 呼び返しの中で割り当てを 10,000 回繰り返した後に、C が引数の配列を読む | 元の値 | I10 |
| `alloca` の動作が、番地を C に渡した後で `Ptr` を使わない | 動作の終わりまで元の値 | I10 |
| `unsafeUseAsCStringLen` の動作が例外を投げる | 解放は 1 回だけ | I10 |
| C が `Ptr (Ptr a)` の先に番地を書く | `peek` がその番地を返す | I11 |
| Haskell が `Ptr (Ptr a)` の先に管理された番地を書く | C が読んだ番地の先に、同じ値がある | I11 |
| 呼び返しの中で `mallocBytes` した番地を C が `free` する | 正しく終わる | I9 |
| 空の `ByteString` を `unsafeUseAsCStringLen` で C に渡す | `NULL` でない番地と、長さ `0` | I10 |
| `mallocForeignPtrBytes 0` の番地を C に渡す | `NULL` でない番地 | I10 |
| C が `malloc` した領域を `unsafePackMallocCStringLen` に渡す | 同じ中身。領域の解放は 1 回だけ | I9 |
| `errno` を `ENOENT` にして戻る C の関数の後に、文字列を出力してから `getErrno` | `ENOENT` | I12 |
| `capi` の `"H.h &F"` を `newForeignPtr` に渡す | 1 回だけ呼ぶ | I6 |
| `ccall` と `capi` で、同じ C の関数を宣言する | どちらも正しい結果 | I1 |
| `foreign import ccall "wrapper"` | 決めた文面の誤り | I8 |
| 引数に `Text` を持つ宣言 | 決めた文面の誤り | I8 |
| wasm32-wasip1 を対象にする | 決めた文面の誤り | I8 |

## 受けいれ条件

- A1: 不変条件の表の全ての入力が、aarch64-apple-darwin と x86_64-unknown-linux-gnu で期待のとおりになる。
- A2: 呼び返しの試験が、AddressSanitizer を有効にした C と一緒に、誤りを出さずに通る。
- A3: 調査で数えた 92 個の宣言のうち、wasm だけの入り口のほかの全てから、C を生成できる。
- A4: `Golem.Font` をリンクしたプログラムが、フォントを一つ開いて字形の数を読み、GHC で作ったプログラムと同じ値を返す。
  `Golem.Font` が要るほかのライブラリがそろうまでは、同じ宣言を写した小さなプログラムで確かめる。
- A5: 既存の試験が通る。
- A6: 試験の C と Haskell を GHC 9.10.3 でも組んで動かし、出力と終了コードが mimoid と一致する。
  GHC と違うと決めた、後始末を呼ぶ時点と `unsafePackCStringLen` の写しは除く。
- A7: `scripts/check-peg-runtime-mcor.sh` が使う入力を、変更の前と後の `mimoid-hs` で `--emit mcor` にコンパイルし、二つのファイルがバイト単位で等しい。
  `foreign` の宣言が無いプログラムの速さが変わらないことを、これで確かめる。
- A8: `foreign` の宣言を持つプログラムでも、peg-runtime の `Peg.Runtime.Cbor.Direct` が、GHC と同じバイト列を作る。
  このモジュールは、`mallocBytes` の領域から `ByteString` を作るためである。

## テスト設計

`languages/haskell/tests/adr0184.rs` に、不変条件ごとの試験を置く。
C の側は `languages/haskell/tests/ffi/` に置く。

- `adr0184_i1_values_round_trip`: 型ごとに、境界の値と、シード値を固定した 1,000 個の値を往復させる。
- `adr0184_i2_io_calls_happen_in_order`
- `adr0184_i3_pure_calls_are_shared`
- `adr0184_i4_callbacks_preserve_the_outer_computation`: `Golem.Emet.Embed` と同じ、番地を渡して呼び返す形を使う。
- `adr0184_i5_uncaught_exception_in_export_aborts`
- `adr0184_i6_finalizers_run_once`
- `adr0184_i7_output_without_ffi_is_unchanged`
- `adr0184_i8_unsupported_declarations_are_errors`
- `adr0184_i9_raw_addresses_round_trip`
- `adr0184_i10_managed_bytes_stay_alive_across_callbacks`: 呼び返しの中で割り当てと解放を繰り返し、解放したセルを C の側から塗りつぶして確かめる。
- `adr0184_i11_pointer_cells_are_shared_with_c`
- `adr0184_i12_errno_is_saved`

I4 は、実装の最初に試作で確かめる。
今の実行時が呼び返しに耐えなければ、実行時の変更を別の ADR で決めてから、`foreign export` を実装する。
`foreign import` は、それを待たずに実装してよい。

## トレードオフ

### mimoid が C の関数を直接に呼ぶ案

生成した C を挟まなければ、呼び出しは速くなり、C のコンパイラも要らない。
しかし、全ての対象の呼び出し規約を、浮動小数点数と 32 ビットの整数まで含めて、mimoid の二つのバックエンドが持つ必要がある。
`capi` のマクロは、ヘッダーを読まずには呼べない。
関数を呼ぶ `foreign import` の宣言 71 個のうち 49 個が `capi` なので、C のコンパイラはどちらにしても要る。

### `DirectExtern` を使う案

`HostDispatchMode::DirectExtern` は、番号の振り分けをせずに、`__mimoid_host_<名前>` を直接に呼ぶ。
番号で分ける分だけ速い見込みだが、計っていない。
今の `mimoid-hs` は、標準ライブラリの入出力に振り分けの表を使うので、二つの方法を混ぜることになる。
まず表の方法で動かし、遅さが問題になったときに変える。

### 後始末を参照の数で決める案

値が使われなくなった時点で後始末を呼べば、フォントを多く開くプログラムのメモリーが減る。
しかし、割り当て器がセルを捨てるときに C の関数を呼ぶ仕組みが、実行時に要る。
golem が使わなくなったフォントをどれだけ持ち続けるかは、計っていない。

### 全ての `Ptr` を生の番地にする案

`Ptr` を C の番地だけにすれば、読みかたが一つになる。
しかし、`ByteString` の中身と `alloca` を、参照の数で管理するバイト列から C の `malloc` に移すことになる。
peg-runtime は、`ByteString` の中身を `Ptr` で読むので、速さとメモリーの管理をやり直す必要がある。
wasm でも、同じ割り当ての仕組みを二つ持つことになる。

### `Addr#` に構築子を足す案

生の番地のための構築子を足せば、型の上で二つを見分けられる。
しかし、`Addr#` を照合する全てのライブラリの関数が、`foreign` の無いプログラムでも構築子を調べることになる。

### wasm を同時に支える案

golem-wasm と peg-hs の wasm の入り口は、`foreign export` を使う。
wasm では、公開の仕組みと C の標準ライブラリがネイティブと違い、決めることが別にある。
golem のコマンドを動かす目的には要らないので、分ける。

## 参考文献

- [GHC 9.10.3 User's Guide: Foreign function interface](https://downloads.haskell.org/ghc/9.10.3/docs/users_guide/exts/ffi.html)
- [Haskell 2010 Report: Foreign Function Interface](https://www.haskell.org/onlinereport/haskell2010/haskellch8.html)
