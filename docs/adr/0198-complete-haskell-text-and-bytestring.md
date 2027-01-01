# ADR 0198: Haskell の `Data.Text` と `Data.ByteString` を、遅延の型も含めて GHC に合わせる

Status: superseded-pending {"changes":[{"part":"「実装しないこと」の `Data.ByteString.Builder.Prim` と `Data.ByteString.Builder.Extra`","by":["docs/adr/0341-support-the-haskell-extensions-that-golem-packages-need.md"],"kind":"replace"}]}

## 文脈

mimoid の `Data.Text` と `Data.ByteString` は、peg-runtime が使う関数だけを持つ。
`Data.ByteString` は、GHC の 117 個の公開の名前のうち 15 個しか無い。
遅延の `Data.Text.Lazy` と `Data.ByteString.Lazy` は、正格の型を包んだだけの型で、少しずつ作る値を扱えない。

golem-layout は、`Data.Text` の 9 個と `Data.ByteString` の 8 個の、足りない名前を使う。
ほかの ADR が全部入ったとき、この ADR で通るモジュールは 86 個のうち 15 個増える。
一つのまとまりとしては、golem の中で最も多い。

この ADR は、文字列の型の表現を決め、公開の名前を text 2.1.3 と bytestring 0.12.2.0 に揃える。
どちらも、GHC 9.10.3 が持つ版である。

## 調査した事項

調べた版は、mimoid main `d38130c` のリリースビルドと、GHC 9.10.3 である。
コードの場所は、main `d38130c` の `languages/haskell/` の中のものである。
調査は 2026-12-23 に、macOS の aarch64 で行った。

### 無い名前

| モジュール | 公開の名前 | 無い名前 | 使うパッケージ |
| --- | ---: | ---: | ---: |
| `Data.ByteString` | 117 | 102 | 64 |
| `Data.Text` | 111 | 60 | 48 |
| `Data.ByteString.Lazy` | 112 | 108 | 46 |
| `Data.ByteString.Char8` | 133 | 107 | 26 |
| `Data.Text.Lazy` | 114 | 102 | 26 |
| `Data.Text.Encoding` | 37 | 31 | 21 |
| `Data.ByteString.Builder` | 68 | 60 | 16 |
| `Data.Text.Encoding.Error` | 11 | 9 | |
| `Data.Text.IO` | 13 | 9 | |
| `Data.Text.Lazy.Builder` | 9 | 4 | |

「使うパッケージ」は、golem の全体が固定する外部の 157 パッケージのうち、そのモジュールを import する数である。

次のモジュールは、モジュールごと無い。
`Data.Text.Read`、`Data.Text.Lazy.Read`、`Data.Text.Lazy.IO`、`Data.Text.Lazy.Encoding`、`Data.Text.Lazy.Builder.Int`、`Data.Text.Lazy.Builder.RealFloat`、`Data.ByteString.Lazy.Char8`、`Data.ByteString.Short` である。

golem-layout から届くモジュールが使う足りない名前は、次のとおりである。

- `Data.Text` の `find`、`groupBy`、`index`、`justifyRight`、`last`、`reverse`、`tail`、`tails`、`unsnoc`
- `Data.ByteString` の `all`、`concat`、`elemIndices`、`findIndex`、`foldl'`、`index`、`replicate`、`singleton`
- `Data.Text.Encoding` の `decodeUtf8`、`Data.ByteString.Lazy` の `null`
- toml-parser が使う `Data.Text.Read` の `decimal`、`signed`

### 今の表現

| 型 | 今の表現 | GHC |
| --- | --- | --- |
| `Text` | `data Text = Text Array Int Int`。UTF-8 と、開始の位置と、長さ | 同じ |
| 遅延の `Text` | 正格の `Text` の `newtype` | 正格の `Text` を塊とする、遅延のリスト |
| `ByteString` | 中間表現のバイト列そのもの。位置を持たない | バイト列への参照と長さ。一部を写さずに切り出せる |
| 遅延の `ByteString` | 正格の `ByteString` の `newtype` | 正格の `ByteString` を塊とする、遅延のリスト |

[ADR 0049](0049-haskell-base-library-for-peg-runtime.md) の「モジュールごとの作り」が、この表現を決めた。
[ADR 0050](0050-call-haskell-functions-from-a-host-with-byte-strings.md) は、`ByteString` の値を、公開の関数の境界でそのまま受け渡すと決めた。
`(Int, ByteString)` を返す関数では、組の二つ目も、バイト列そのものとして渡す。

`ByteString` の `take`、`drop`、`stripPrefix` は、写しを作る（`lib/Data/ByteString.hs` の `slice`）。
`B.drop 1` を空になるまで繰り返す CPU 時間は、次のように長さの 2 乗に近く伸びた。

| 長さ | 2 万 | 4 万 | 8 万 |
| --- | ---: | ---: | ---: |
| 秒 | 0.09 | 0.23 | 0.64 |

位置を足したときの読み取りの費用を、利用者の側に同じ形の型を書いて測った。
10 万バイトを 50 回足し合わせる CPU 時間の、3 回のうちの最小は、次のとおりである。

| 形 | 秒 |
| --- | ---: |
| 今の `unsafeIndex` | 1.85 |
| 正格の位置と長さを持つ型を通し、毎回位置を足す | 2.04 |
| ループの前に、位置を一度だけ取り出す | 1.81 |

機械の負荷が高いときの値で、比べるためだけに使う。

`Text` の中の配列も、今の `ByteString` と同じバイト列である。
`Data.Text.Array` は、`unsafeCoerce` で二つを行き来する（`lib/Data/Text/Array.hs:19-23`）。

### 境界での受け渡し

公開の関数を呼ぶ側は、二つある。

| 呼ぶ側 | mimoid の入口 | 型の情報 |
| --- | --- | --- |
| Rust などのホスト | CLI、`compile_program`、`compile_program_with_exports` | `AbiManifest` |
| emet などのフロントエンド | `HaskellCompileOutput` を返す `compile_program_with_options`、`compile_program_with_parser_and_options`、`compile_base_library_module_with_parser_and_options` | `HaskellInterface` |

emet は、`hs::Data::ByteString::ByteString` を一つの型として扱う（`tett23/emet ADR 0153`、採択済み）。
構築子のフィールドから取り出した値も、型変数で返った値も、変換せずに次の関数へ渡す。
そのため、関数の引数ではバイト列そのもの、フィールドの中では三つのフィールドの値という形にすると、二つを取り違える。

三つのフィールドを持つ型 `B3` を利用者の側に書き、Haskell だけのプログラムと、emet から呼ぶプログラムで確かめた。
mimoid は main `0731243`、emet は `0.1.0` の手元のビルドで、0153 の実装の前のものである。

| 試したこと | 結果 |
| --- | --- |
| フィールドに入れた長さ 2 の切り出しを、バイト列と思って長さを読む | `3`。正しい値は `2` |
| emet が、`B3` を変換せずに、別の関数、`id`、`Map Int B3`、利用者の `data` のフィールドを通して受け渡す | 全て正しい値 |

emet と mimoid は、`Text` を、今も三つのフィールドの値のまま受け渡している。
`ByteString` も同じ形にすれば、同じ扱いになる。

公開の関数を包む関数で変換する費用を、20 万回の呼び出しで測った。
切り出し 1 回を含む CPU 時間の、3 回のうちの最小である。

| 形 | 1,000 バイト | 1 万バイト |
| --- | ---: | ---: |
| 変換しない | 0.09 秒 | 0.12 秒 |
| 包む。結果が全体なので写さない | 0.30 秒 | 測っていない |
| 包む。結果が切り出しなので写す | 0.45 秒 | 0.76 秒 |

呼び出し 1 回あたりでは、変換しないときの約 0.5 マイクロ秒が、写すと 2.3 から 3.8 マイクロ秒になる。
emet への道でも変換すると、`B.drop 1` を emet から繰り返す時間は、長さの 2 乗のままになる。

今の包む関数が返す値を、C から呼んで調べた（main `0731243`、aarch64-apple-darwin）。

| 結果の型と式 | ホストが受け取るもの |
| --- | --- |
| `Maybe ByteString`。`Just (B.pack [1, 2, n])` | `Just` の中は、未評価の値 |
| `Maybe ByteString`。先に評価した値の `Just` | `Just` の中は、バイト列 |
| `Maybe ByteString`。`Just (error "boom")` | `Just` の中は、未評価の値。例外は起きない |
| `IO ByteString` | 動作を表す関数の値 |

組の要素は、包む関数が評価してから返す（[ADR 0131](0131-auto-force-ffi-return-and-reclaim-remaining-parser-heap.md)）。
評価を進める `__mimoid_force` は、ネイティブの静的なライブラリでは外から呼べないので、ホストは未評価の値を読めない。

### 塊の大きさ

GHC 9.10.3 で、遅延の値の塊を `toChunks` で調べた。
bytestring は長さをバイトで、text は文字で示す。

| 作りかた | 塊の長さ |
| --- | --- |
| `L.pack`、`L.filter` | 32 から 2 倍ずつ 2,048 まで増え、その後は 4,080 |
| `L.unfoldr`、`L.iterate` | 32 から 2 倍ずつ増え、16,384 でも止まらない（その先は調べていない） |
| `L.repeat` | 4,080 |
| `L.replicate` 20 万 | 初めに余りの 80、その後は 4,080 |
| `BB.toLazyByteString` に、小さい部品 | 初めが 4,080、その後は 32,752 |
| `BB.byteString` で 9,000 バイトの部品を三つ | 部品のまま、9,000 が三つ |
| `TL.pack`、`TL.unfoldr` に ASCII の文字 | 16,365 |
| `TL.pack` に 3 バイトの文字 | 5,455 |
| `TL.replicate` 10 万と `"ab"` | 初めに余りの 3,584、その後は 16,368 |
| `TB.toLazyText` に、ASCII の 1 文字の部品 | 109 |
| `TB.toLazyText` に、2 文字の `Text` の部品 | 112 |
| `TB.toLazyText` に、500 文字の部品を三つ | 部品のまま、500 が三つ |

大きさの定数は、bytestring が 4,080 と 32,752 バイト、text が 112 と 16,368 バイトである（`smallChunkSize` と `defaultChunkSize`）。

### 結果の違い

文字列を使う小さなプログラムを 32 本作り、GHC と比べた。
出力が同じものは 3 本だけだった。
多くは名前が無いためのコンパイルの誤りで、両方で動くものの違いは次のとおりである。

| 式 | GHC | mimoid |
| --- | --- | --- |
| `T.toUpper "straße ŉ ﬁ"` | `"STRASSE \700N FI"` | `"STRA\223E \329 \64257"` |
| `T.toLower` に `İ` と大文字のギリシャ文字 | `"i\775…"`、小文字 | 変わらない |
| `print (B.pack [0, 34, 65])` の `NUL` | `\NUL` | `\0` |
| `T.head ""`、`T.splitOn "" "a"` | 文面のある例外 | 終了コード 133 |

`toUpper` は、1 文字ずつ `Data.Char` の関数で変える（`lib/Data/Text.hs:189-190`）。
text は、1 文字が最大 3 文字に変わる Unicode の対応を使う。

遅延の型の、GHC の結果は次のとおりである。
mimoid では、どれも名前が無い。

| 式 | GHC |
| --- | --- |
| `TL.take 5 (TL.cycle "ab")` | `"ababa"` |
| `TL.head` に、最初の塊だけがあり、残りが `undefined` の値 | `'a'` |
| `TL.take` に、無限の `Builder` の結果 | 終わる |
| `L.take 3 (L.cycle …)` | 終わる |

### 本物のソース

| | text 2.1.3 | bytestring 0.12.2.0 |
| --- | --- | --- |
| 正格の型の主なモジュール | 1,054 行 | 1,127 行 |
| 遅延の型の主なモジュール | 915 行 | 845 行 |
| C の関数 | `_hs_text_*` と、simdutf（C++） | `fps_*` など |
| 使う拡張 | `CPP`、`MagicHash`、`UnliftedFFITypes` など | `CPP`、`MagicHash`、`UnliftedFFITypes` など |
| ライセンス | BSD-2 | BSD-3 |

text の大文字小文字の対応は、`CaseMapping.hs` にある。
Unicode 16.0 の `CaseFolding.txt` と `SpecialCasing.txt` から作った、6,071 行のファイルである。
`Data.Char` の版（15.1.0）と違う。

### コンパイルの時間

`Data.Text` と `Data.ByteString` を import すると、`main = print 1` の 1.91 秒が、2.92 秒になる。
型推論が、使わない関数も全て調べるためである。
[ADR 0197](0197-complete-the-general-haskell-modules.md) の 10 節が、これを直す。

## 実装すること

### 1. `ByteString` に位置と長さを持たせる

`ByteString` を、バイト列、開始の位置、長さの三つを正格に持つ型にする。
`take`、`drop`、`splitAt`、`span`、`break`、`split`、`uncons`、`tails` などは、写しを作らない。

`Data.ByteString.Internal` の `BS` のパターンは、今と同じく、`ForeignPtr` と長さの二つを見せる（`src/lower.rs:3614`）。
`ForeignPtr` の番地に、開始の位置を足す。
`BS` で作る式は、番地の種類で分ける。

- 管理された番地なら、バイト列を共有し、番地の位置を開始の位置にする。
- [ADR 0184](0184-call-c-functions-from-haskell.md)（提案中）の生の番地なら、0184 の決定のとおり、中身を新しいバイト列に写し、開始の位置を 0 にする。
  生の番地の位置は C の番地そのものなので、開始の位置には使えない。
- 長さが 0 なら、番地を読まずに空の値を作る。

生の番地の分は、0184 とこの ADR のうち、後に実装するほうが足す。

`copy` は、使う部分だけの新しいバイト列を作る。

バイトを順に読む関数は、開始の位置をループの前に取り出し、番号に足す。
読み取りのたびに位置を足さないためである。

`ShortByteString` は、位置を持たないバイト列そのものとする。

`Text` の配列は、位置を持たないバイト列のままにする。

標準ライブラリの次の場所は、`ByteString` とバイト列が同じ表現だと仮定し、`unsafeCoerce` で行き来する。
型検査では見つからないので、全て直す。

| 場所（`languages/haskell/lib/`） | 直しかた |
| --- | --- |
| `Data/Text/Array.hs:19-23` | 中のバイト列を取り出すか、位置と長さを付ける |
| `Data/Array/Byte.hs:36` の `byteArrayFromList` | 新しく作ったバイト列を使う |
| `Data/ByteString/Unsafe.hs:59` の `unsafePackCStringLen` | 書き込み先を `Bytes` として扱う |
| `Data/ByteString/Unsafe.hs:68` の `unsafePackMallocCStringLen` | バイト列に、位置 0 と長さを付ける |

`ByteString` を作る途中の書き込み先は、`Bytes` とする。
標準ライブラリの中の `unsafeCreate`、`pokeByte`、`copyBytes` は、書き込み先を `Bytes` で受け取る形に直し、GHC と同じ型で公開する `unsafeCreate` とは別の名前にする。

`decodeUtf8` の仲間は、入力が元のバイト列の全体なら今と同じく共有し、一部なら使う部分だけを写す。
小さい `Text` が、大きいバイト列を残さないためである。
`encodeUtf8` は、写さずに、`Text` の位置と長さを持つ `ByteString` を作る。

### 2. 境界での受け渡し

Haskell の中では、`ByteString` の値は、どこにあっても 1 節の三つのフィールドの値である。
境界の形は、呼ぶ側で分ける。

#### フロントエンドへの道

`HaskellCompileOutput` を返す入口では、変換しない。
引数、結果、リスト、組、`data` のフィールド、型変数で渡る値の全てが、三つのフィールドの値である。
`Text` の今の扱いと同じである。

フロントエンドには、次を約束し、仕様に書く。

- 構築子の名前は `Data.ByteString.Internal.BytesSlice` で、タグは名前から求める。
- フィールドは順に、バイト列、開始の位置、長さで、どれも評価済みである。
- フロントエンドが作る値も、I3 を満たす。

`HaskellInterface` の `ByteString` の名前は変えない。
emet は、`Haskell.fromByteString` と `Haskell.toByteString` で、二つの表現が同じだと仮定する。
この二つを直す変更は、`tett23/emet ADR 0160`（提案中）が決める。

#### ホストへの道

CLI、`compile_program`、`compile_program_with_exports` では、[ADR 0050](0050-call-haskell-functions-from-a-host-with-byte-strings.md) の、ホストから見える形を変えない。
公開の関数の引数と結果の `ByteString` は、これからもバイト列そのものとして受け渡す。
公開の関数を包む関数が、次のように変える。

- 引数では、位置 0 と、バイト列の長さを付ける。
- 結果では、位置が 0 で、長さがバイト列の長さに等しければ、中のバイト列をそのまま渡す。
  違うときは、写しを作る。

この変換は、型の中で、正格の `ByteString` が次の場所にあるときに行う。
場所は入れ子にできる。

| 場所 | 変えかた |
| --- | --- |
| 引数か結果そのもの | 上のとおり |
| 組、`Maybe`、`Either` の要素 | 要素を変えて、作り直す |
| 関数の引数と結果。組、`Maybe`、`Either` に入った関数も含む | 呼ばれたときに引数と結果を変える関数で包む |
| `IO` の動作の結果 | 動かしたときに結果を変える動作で包む。動作は、公開の関数を呼んだだけでは動かさない |

結果を変えるときは、変える `ByteString` と、そこに届くまでの構築子、関数、動作の値を評価する。
`Just (error "boom")` を `Maybe ByteString` として返す関数は、呼んだときに例外になる。
ホストは未評価の値を読めないので、組の要素と同じ扱いにする。
`Maybe Int` のように、変える場所の無い型の要素は、今と同じく評価しない。
Haskell の中とフロントエンドへの道では、評価の時点は変わらない。

次の値は変換しない。

| 値 | ホストでの扱い |
| --- | --- |
| リスト、`Map`、利用者の `data` の中の `ByteString` | 三つのフィールドの値。`Text` と同じく、構築子の値として読む |
| 型変数で渡る値 | 中を見ない。ホストは、受け取った値を、同じ型変数の場所にだけ渡せる |
| 遅延の `ByteString`、正格と遅延の `Text` | 構築子とフィールドの値 |

今は、一つ目の行の `ByteString` を、バイト列そのものとして渡している。
ホストが中のバイト列を要るときは、`ByteString` を結果に返す Haskell の関数を書く。
包む関数が変換するので、ホストは二つの表現を見分けなくてよい。

`AbiManifest` でバイト列の型を書くのは、包む関数が変換した場所だけにする。
今の `type_param_types`（`src/lower.rs:384-405`）は、`.ByteString` で終わる名前の引数を全てバイト列とみなし、遅延の型も含めてしまう。
判定を、正格の型の完全な名前 `Data.ByteString.Internal.ByteString` との一致に直す。
フロントエンドへの道では、引数の型を `Unknown` とする。
構築子のフィールドの型は、Haskell では今も全て `Unknown` で（`languages/common/src/ir.rs:95`）、この ADR では変えない。
`echoBytes` の結果 `(Int, ByteString)` も、組の構築子 `_Tuple2` のフィールドは二つとも `Unknown` と書く。
一つの構築子を、プログラムの全ての二つ組が使うので、関数ごとの型を書けないためである。
ホストは、二つ目がバイト列であることを、Haskell の型から知る。

#### 入出力

[ADR 0140](0140-standalone-native-host-dispatch-bs-io-and-lib-api.md) のホスト効果の引数は変えない。
読み込みは、新しく作ったバイト列を渡すので、変わらない。
`hPut` は、位置が 0 なら、中のバイト列と長さをそのまま `rt_hput_bytes` に渡す。
位置が 0 でなければ、使う部分を写してから渡す。
[ADR 0196](0196-write-haskell-handles-to-their-own-files.md) の書き込みも、同じ形で渡す。

### 3. 遅延の `Text` と `ByteString`

遅延の型を、GHC と同じ、塊のリストにする。

```haskell
data Text = Empty | Chunk !T.Text Text            -- Data.Text.Internal.Lazy
data ByteString = Empty | Chunk !S.ByteString ByteString  -- Data.ByteString.Lazy.Internal
```

- 空の塊を作らない。
- `fromStrict` は、一つの塊か `Empty` を作り、写さない。
- `toStrict` は、塊が一つなら写さない。
- `Eq`、`Ord`、`Show` と、塊を見せない公開の関数の結果は、塊の切れ目で変わらない。
- 塊の大きさは、調査の「塊の大きさ」の表のとおりにする。
  表に無い関数も、GHC のソースと同じ大きさにする。

塊を見せるのは、`toChunks`、`foldrChunks`、`foldlChunks` と、構築子 `Chunk` と `Empty` である。
mimoid のバイト列の見出しの大きさは、GHC と違う。
それでも同じ長さにするのは、`toChunks` の結果を GHC と一致させるためである。

`Builder` の結果も、塊を順に、求められた分だけ作る。
ただし、`toStrict (toLazyByteString b)` と、`TL.toStrict (TLB.toLazyText b)` は、塊を経由せず、今と同じく一つのバイト列に直に書く。
peg-runtime が使う経路で、今の速さを保つためである。
結果は、塊を経由したときと同じである。

### 4. 大文字と小文字

`T.toUpper`、`T.toLower`、`T.toTitle`、`T.toCaseFold` と、遅延の同じ関数を、text 2.1.3 と同じ対応にする。
対応の表は、Unicode 16.0.0 の `UnicodeData.txt`、`SpecialCasing.txt`、`CaseFolding.txt` から作る。
[ADR 0197](0197-complete-the-general-haskell-modules.md) の `scripts/gen-haskell-unicode.py` に、版の違うもう一つの表として足す。

言語と前後の文字で決まる対応は使わない。
text も使わないためである。
表に無い文字は、変えない。

`Data.Char` の 15.1.0 とは版が違うが、GHC 9.10.3 に付く二つのパッケージも同じく違う。
この違いも、GHC と一致させる。

ASCII だけの `Text` は、表を引かずに変える。

### 5. 符号

`Data.Text.Encoding` と `Data.Text.Encoding.Error` の、公開の名前を全て足す。

- `decodeUtf8With` は、不正なバイトごとに、`OnDecodeError` の関数を text と同じ回数、同じ引数で呼ぶ。
  `lenientDecode` で `[97, 255, 98, 0xE3, 0x81]` を読むと、`"a\65533b\65533\65533"` になる。
- `decodeUtf8` は、不正な入力で `UnicodeException` を投げる。
- `streamDecodeUtf8With` は、文字の途中で切れた入力を、次の入力につなぐ。
- UTF-16 と UTF-32 の、両方のバイト順を読み書きする。
- `decodeLatin1` と `decodeASCII` を足す。

`UnicodeException` の `show` は、GHC と同じ文面にする。

### 6. モジュールと名前

調査の表と一覧のモジュールに、公開の名前を全て足す。
次の内部のモジュールも、peg-runtime と外部のパッケージが使うので、使われる名前を足す。
`Data.ByteString.Internal`（32 パッケージ）、`Data.ByteString.Unsafe`（18）、`Data.ByteString.Lazy.Internal`（18）である。

次の名前は、足さないか、ほかの ADR が足す。

| 名前 | 扱い |
| --- | --- |
| `readFile`、`hGetContents`、`hPutStr`、`interact` など、`Handle` とファイルの関数 | [ADR 0196](0196-write-haskell-handles-to-their-own-files.md) |
| `packCString`、`useAsCString` など、C の番地の関数 | [ADR 0184](0184-call-c-functions-from-haskell.md) が足すものを使う。無いものはこの ADR が足す |
| `initsNE`、`tailsNE` など、`NonEmpty` を使う名前 | [ADR 0200](0200-add-nonempty-and-foldable1.md) |
| `readInteger`、`integerDec`、`Data.Text.Read` の `Integer` | [ADR 0175](0175-make-haskell-integer-exact.md) の後 |
| `doubleDec`、`formatDouble`、`Data.Text.Lazy.Builder.RealFloat` | [ADR 0181](0181-match-ghc-floating-point-functions.md) の、小数の桁を出す関数を使う |
| `rational`、`fromRational` を使うもの | [ADR 0188](0188-make-haskell-rational-exact.md) の後 |
| `unpackCString#`、`unpackCStringAscii#` | 足さない。GHC が作るコードのための名前である |
| `Data.ByteString.Builder.Prim` | 足さない。別の小さな言語で、使うパッケージが少ない |

`:<`、`:>`、`Empty` は、`PatternSynonyms` で足す。
演算子の名前のパターンシノニムは、今は構文の誤りになる。
`:<` と `:>` は、[ADR 0199](0199-complete-haskell-containers.md) の 6 節の後に足す。

### 7. 例外と文面

`T.head`、`T.index`、`B.index`、`T.splitOn` などの部分関数は、GHC と同じ文面の `ErrorCall` を投げる。
例外の型と、文面を標準エラーに書くことは、[ADR 0190](0190-check-the-type-of-haskell-exceptions.md) に従う。

`Text` と `ByteString` に、`Read`、`IsList`、`IsString`、`Semigroup`、`Monoid`、`Ord`、`Show` を揃える。

### 8. ソースの取り込みかた

関数は、mimoid の表現の上に書く。
`groupBy`、`justifyRight`、`Data.Text.Read`、`Builder.Int` のように、C の関数にも融合にも頼らないものは、本物のソースから関数ごとに写す。
写した関数は、[ADR 0197](0197-complete-the-general-haskell-modules.md) の `languages/haskell/lib/NOTICE` に、元の版、ファイル、ライセンスの全文を書く。

### 仕様書と、ほかの ADR

[仕様](../specifications.md)の、`ByteString` の表現、境界の受け渡し、標準のライブラリのモジュールの一覧を直す。

この ADR を採択したら、次の決定はこの ADR が置き換える。

- [ADR 0049](0049-haskell-base-library-for-peg-runtime.md) の「モジュールごとの作り」のうち、`Data.ByteString` が位置を持たないことと、`Text` と `ByteString` の遅延の型が正格の型と同じ表現であること。
- [ADR 0050](0050-call-haskell-functions-from-a-host-with-byte-strings.md) の「Haskell の `ByteString`」のうち、中の表現をそのまま渡すこと。
  ホストから見える形は、2 節に書いた場所では変わらない。
- 同じ ADR の不変条件 I2 のうち、2 節の一覧に無い場所の `ByteString`。
  リストや利用者の `data` の中の値は、バイト列ではなく、三つのフィールドの値になる。
- 同じ ADR の不変条件 I4 のうち、Haskell の関数が返す構築子のフィールドを、`AbiManifest` にバイト列の型として書くこと。
  引数か結果そのものは、0050 のとおりにする。
  中間表現を直に書いた 0050 の試験は、変わらずに通る。

[ADR 0197](0197-complete-the-general-haskell-modules.md) を先に実装する。
`isSpace` などの述語、`Read`、使わない関数を調べない仕組みを使うためである。
この ADR を含む mimoid へ emet の版を上げるときは、同じ PR で `tett23/emet ADR 0160`（提案中）を実装する。
版だけを上げると、emet は、`ByteString` を渡す所でメモリを誤って読む。

[ADR 0179](0179-report-unexported-constructors-in-haskell-interface.md)（提案中）の `declared_constructors` には、`BytesSlice` が入り、`has_hidden_constructors` は真になる。
0179 は、`ByteString` を、宣言にコンストラクタが無い型の例に挙げている。
この ADR の後は、この例に当たるのは `Int` だけである。
`Data.ByteString.Internal` の `ByteString (..)` が公開するのは、今と同じく `BS` だけにする。
[ADR 0184](0184-call-c-functions-from-haskell.md)（提案中）の、空の `ByteString` を C に渡すときに長さ 1 のバイト列を作る決定は、長さが 0 の切り出しにも当てはめる。

[ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) の `Word8` は、`ByteString` の要素の型になる。
[ADR 0186](0186-erase-haskell-newtype-constructors.md) は、`newtype` を消すが、この ADR の三つのフィールドの型は `data` なので、関わらない。
[ADR 0222](0222-allocate-large-blocks-from-spans.md) は、大きいバイト列の確保を速くするもので、決定は重ならない。
[ADR 0174](0174-keep-local-constructor-fields-alive.md)、[ADR 0176](0176-split-thunks-only-on-captured-children.md)、[ADR 0177](0177-remove-extra-dup-from-call-cse.md)、[ADR 0180](0180-identify-haskell-classes-by-qualified-name.md)、[ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md)、[ADR 0185](0185-remove-the-4096-bit-limit-of-exact-integers.md)、[ADR 0187](0187-call-local-haskell-functions-directly.md)、[ADR 0189](0189-tell-the-haskell-frontend-which-extensions-are-on.md)、[ADR 0221](0221-support-the-rest-of-ghc2021.md) とは、重なる決定が無い。

## 実装しないこと

- 融合の規則と、`Data.Text.Internal.Fusion`。
- SIMD を使う検索と検査。
- `Data.Text.ICU` などの、言語ごとの大文字小文字の変換。
- `Data.ByteString.Builder.Prim` と `Data.ByteString.Builder.Extra`。
- text と bytestring の、ほかの版との互換。

## 型とデータ構造

```haskell
-- languages/haskell/lib/Data/ByteString/Internal.hs
-- | The bytes, the offset of the first byte, and the number of bytes.
data ByteString = BytesSlice !Bytes !Int !Int

-- Used only by the wrappers for hosts.
toHostBytes :: ByteString -> Bytes
fromHostBytes :: Bytes -> ByteString
```

`Bytes` は、中間表現のバイト列の型である。
`Bytes`、`BytesSlice` と二つの関数は、標準ライブラリの中だけで使い、利用者のモジュールからは参照できない。

`ValType` と `AbiFuncSig` の形は変えない。

## CLI の呼び出しとヘルプ

変えない。

## 不変条件

- I1: `take`、`drop`、`splitAt`、`uncons` と、それらで作る関数は、バイトを写さない。
- I2: ホストへの道では、2 節の一覧の場所にある `ByteString` は、ホストから見て、この変更の前と同じバイト列である。
- I3: `BytesSlice b o n` では、`0 <= o`、`0 <= n`、`o + n` がバイト列の長さ以下である。
- I4: 遅延の型は空の塊を持たず、塊を見せない公開の関数の結果は、塊の切れ目によらない。
- I5: 遅延の型の関数は、求められた塊より先を求めない。
- I6: `toUpper`、`toLower`、`toTitle`、`toCaseFold` は、全ての文字で GHC と一致する。
- I7: 符号の関数は、任意のバイト列で、GHC と同じ結果か同じ例外になる。
- I8: `Text` の中身は、いつも正しい UTF-8 である。
- I9: フロントエンドへの道では、`ByteString` の値は、どの場所でも、型変数で渡っても、`BytesSlice` の値である。
- I10: 遅延の値の `toChunks` は、GHC と同じ長さの塊を返す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 100 万バイトに `B.drop 1` を繰り返す | 時間が長さに比例する | I1 |
| `echoBytes (B.drop 3 b)`、`(Int, ByteString)` と `Maybe ByteString` を返す関数を Rust から呼ぶ | 同じバイト列 | I2 |
| `ByteString -> IO ByteString` の関数を Rust から呼び、返った動作を動かす | 切り出した部分のバイト列。動かすまで何も起きない | I2 |
| `Maybe (ByteString -> ByteString)` を返す関数を Rust から呼び、中の関数にバイト列を渡す | 切り出した部分のバイト列 | I2 |
| `Just (B.drop 1 b)` を、評価せずに返す関数を Rust から呼ぶ | `Just` の中は、評価済みのバイト列 | I2 |
| `Just (error "boom")` を、`Maybe ByteString` と `Maybe Int` で返す | 前の型では例外、後の型では値が返る | I2 |
| 一部を切り出した値の `hPut` と、`unsafeUseAsCStringLen` | 切り出した部分だけ | I2 |
| `mallocBytes` の番地から `unsafePackMallocCStringLen` で作った値。全体と、一部 | 渡した長さと中身 | I3 |
| `BS` で、管理された番地と、C が返した生の番地から作る。長さ 0 も試す | 渡した長さと中身。後で C のメモリを変えても変わらない | I3 |
| `T.length (decodeUtf8 (B.drop 3 b))` と、`encodeUtf8 (T.drop 1 t)` | GHC と同じ | I3 |
| 遅延の `ByteString` を引数に取る関数の `AbiManifest` | バイト列の型ではない | I2 |
| フロントエンドの入口で作った中間表現を動かし、`B.drop 1` の結果を、フィールド、リスト、`Map Int ByteString`、`id` を通して `B.length` に渡す | 正しい長さ | I9 |
| 調査の「塊の大きさ」の表の式の `toChunks` | 表と同じ長さ | I10 |
| `B.take (-1)`、`B.drop 100`、空の値の切り出し | GHC と同じ | I3 |
| 同じ中身で、切れ目の違う遅延の値の `==`、`compare`、`TL.splitOn` | 切れ目によらない | I4 |
| `L.fromChunks ["", "a", ""]` の `L.toChunks` | `["a"]` | I4 |
| `TL.take 5 (TL.cycle "ab")`、残りが `undefined` の `TL.head` | GHC と同じ | I5 |
| 無限の `Builder` の `TL.take` | 終わる | I5 |
| 全ての文字の `T.toUpper (T.singleton c)` など 4 つ | GHC と同じ | I6 |
| `T.toUpper "straße ŉ ﬁ"` | `"STRASSE \700N FI"` | I6 |
| 1 から 4 バイトの、境界の値を組み合わせたバイト列 | GHC と同じ | I7 |
| 文字の途中で切った入力の `streamDecodeUtf8` | 切らないときと同じ | I7 |
| サロゲートを含む `T.pack` | U+FFFD | I8 |

## 受けいれ条件

- A1: 32 本のプログラムのうち、GHC が受け付けるものの出力が、GHC と一致する。
- A2: 6 節の全ての名前について、GHC の型を注釈にした参照が、型検査を通る。
- A3: A1、I2、I9 の試験が、aarch64-apple-darwin と wasm32-wasip1 で同じ結果になる。
- A4: 8 万バイトの `B.drop 1` の繰り返しの CPU 時間が、4 万バイトのときの 2.5 倍を超えない。
- A5: `unsafeIndex` で全体を足し合わせる CPU 時間と、peg-runtime の CBOR の書き出しの CPU 時間は、変更の前の 1.05 倍を超えない。
- A6: `Data.Text` と `Data.ByteString` を import する小さなプログラムのコンパイルの CPU 時間は、変更の前を超えない。
- A7: peg-runtime の既存の試験と、[ADR 0050](0050-call-haskell-functions-from-a-host-with-byte-strings.md) の試験が通る。

A4 から A6 は、結果を待たずに issue に記録する仕組みにつなぐ。

## テスト設計

32 本のプログラムは、この ADR を起案した作業ツリーの `.wip/mimoid-0198/programs.txt` にある。
`languages/haskell/tests/fixtures/text/` に移し、GHC の出力を隣に置く。

`languages/haskell/tests/adr0198.rs` に、次の試験を置く。

- `adr0198_i1_slices_share_bytes`: 確保したバイト数を数える。
- `adr0198_i2_host_sees_plain_bytes`: 引数、結果、組、`Maybe`、`Either`、`IO`、中に入った関数で確かめる。遅延の型の `AbiManifest` も見る。
- `adr0198_i3_slice_bounds`
- `adr0198_i4_chunk_boundaries`: 同じ中身を、全ての切れ目で分けて比べる。
- `adr0198_i5_lazy_chunks`
- `adr0198_i6_every_character`: 答えのハッシュを、GHC のものと比べる。
- `adr0198_i7_decoders`
- `adr0198_i8_text_is_utf8`
- `adr0198_i9_frontend_sees_one_representation`
- `adr0198_i10_chunk_sizes`

## トレードオフ

### 本物のソースを取り込むか

| 案 | 保守 | 速さ | 一致 |
| --- | --- | --- | --- |
| 本物の text と bytestring をコンパイルする | 版を上げやすい。`UnliftedFFITypes`、`MagicHash` の多くの関数と、C と C++ の部品が要る。wasm にも要る | C の部品は速い。融合が効かない分は遅くなる見込み（推測） | 高い |
| mimoid の表現の上に書き、写せる関数は写す（この案） | 名前が増えたときに足す | 今の peg-runtime の経路を保てる | 試験で確かめる |

本物を取り込むと、`Text` と `ByteString` の配列の表現も、本物のものになる。
境界の受け渡しと、peg-runtime のために速くした組み込みの関数を、作り直すことになる。

### `ByteString` に位置を足すか

足さない案では、境界を変えずに済み、読み取りも速い。
しかし、`uncons` や `drop` を繰り返すふつうのコードが、長さの 2 乗の時間になる。
読み取りの費用は、測った形で 0.98 倍から 1.10 倍だった。
ループの前に位置を取り出せば、ほぼ無くなる。

中間表現のバイト列の値に、一部だけを指す種類を足す案もある。
境界と型を変えずに済むが、全ての読み取りで種類を調べることになり、ほかの言語も遅くなる。

切り出した小さい値が、元の大きいバイト列を残すという欠点は、GHC と同じである。
`copy` で避けられる。

### 境界の形をどう揃えるか

| 案 | emet で値を混ぜて使う | ホスト | 費用 |
| --- | --- | --- | --- |
| 引数と結果だけを、どの道でもバイト列に変える | 取り違える | 変わらない | 呼び出しごとの変換と写し |
| フロントエンドへの道は変換せず、ホストへの道だけ変える（この案） | 正しい | 一覧の場所では変わらない | ホストだけが払う |
| どの道でも変換しない | 正しい | Rust の側の読み書きを全て直す | 無い |
| どの場所でも、バイト列に変える | 正しい | 変わらない | リストや `Map` を全てたどる。型変数の中は変えられない |

この案では、emet の側の変更が要る。
変えるのは二つの変換の関数だけで、`Text` のための同じ形の変換が既にある。

`hPut` のために、`rt_hput_bytes` に位置の引数を足す案もある。
写しは減るが、ネイティブの二つの実装と、この関数を渡す wasm のホストを全て変えることになる。
標準の入出力の費用に比べて写しは小さい見込みなので（推測）、選ばない。

### ホストに渡す `Just` の中を評価するか

評価しない案では、`Just undefined` を返しても例外にならず、GHC の中で使うときと同じになる。
しかし、ホストには未評価の値を読む手段が無く、`Just (B.drop 1 b)` のようなふつうの式の結果も使えない。
変換そのものも、評価するまでできない。
この案は、例外の時点が早くなる代わりに、返った値をいつも読める。

### 一般のコードに役立つか

`Data.ByteString` は 157 パッケージのうち 64、`Data.Text` は 48、遅延の `ByteString` は 46 が使う。
golem-layout が使う名前は少ないので、それだけなら 20 個ほどで済む。
しかし、位置の追加と遅延の型は、外部のパッケージを通すときに必ず要り、後から変えると境界をもう一度変えることになる。

## 参考文献

- [text 2.1.3](https://hackage.haskell.org/package/text-2.1.3)
- [bytestring 0.12.2.0](https://hackage.haskell.org/package/bytestring-0.12.2.0)
- [Unicode 16.0.0 Character Database](https://www.unicode.org/Public/16.0.0/ucd/)
- [Unicode Standard Annex 44: Unicode Character Database](https://www.unicode.org/reports/tr44/)
