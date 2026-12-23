# ADR 0212: Haskell の `System.FilePath` に本物のソースを取り込み、`System.Directory` の残りを足す

Status: accepted-pending {"depends":["docs/adr/0190-check-the-type-of-haskell-exceptions.md","docs/adr/0196-write-haskell-handles-to-their-own-files.md","docs/adr/0197-complete-the-general-haskell-modules.md"]}

## 文脈

mimoid の `System.Directory` には `doesFileExist` と `pathIsSymbolicLink` しか無い。
`System.FilePath` にも六つの関数しか無く、そのうちの `takeDirectory` と `splitDirectories` は、黙って GHC と違う値を返す。
[ADR 0196](0196-write-haskell-handles-to-their-own-files.md) は、ファイルの読み書きを決めたが、`System.Directory` の残りを別の ADR に回した。

golem-layout と peg-hs の閉包の 179 個のモジュールのうち、33 個が、この二つのモジュールの足りない名前で止まる。
見つからない名前の中では、最も多くのモジュールを止める。
golem の残りと、外部のパッケージも、ディレクトリの操作を使う。

この ADR は、`filepath` の本物のソースを取り込み、`System.Directory` の関数をホスト効果の上に書く。
`System.Posix.Directory` の `createDirectory` も足す。
失敗は、0196 の番号と、[ADR 0190](0190-check-the-type-of-haskell-exceptions.md) の `IOException` で知らせる。

## 調査した事項

調べた版は、mimoid main `e123a64` のリリースビルド、GHC 9.10.3、directory 1.3.8.5、filepath 1.5.4.0、golem `506d9c2a2`、peg-hs `758ba17` である。
調査は 2026-12-23 に、macOS の aarch64 で行った。
Linux では動かしていない。

### 使われる名前

最初の目標が使い、mimoid に無い名前は、次の 20 個である。

| モジュール | 名前 | 使う所 |
| --- | --- | --- |
| `System.Directory` | `canonicalizePath`、`doesPathExist`、`makeAbsolute` | `Golem.Project.Paths` |
| `System.Directory` | `createDirectoryIfMissing`、`doesDirectoryExist`、`findExecutable`、`getCurrentDirectory`、`getHomeDirectory`、`getTemporaryDirectory`、`listDirectory`、`removeFile`、`removePathForcibly`、`renameFile` | peg-cli の 7 個のモジュール |
| `System.FilePath` | `makeRelative` | `Golem.Project.Paths` |
| `System.FilePath` | `<.>`、`dropExtension`、`isRelative`、`replaceExtension`、`takeBaseName` | peg-cli の 4 個のモジュール |
| `System.Posix.Directory` | `createDirectory` | peg-cli の `WorkDir.hs:92` |

golem の全体では、このほかに `copyFile`（30 回）、`createFileLink`（11 回）、`createDirectory`（9 回）、`removeDirectoryRecursive`（7 回）、`setPermissions` と `getPermissions`（5 回ずつ）などを import する。
数は、import の行に現れた回数である。

外部の 157 パッケージの、試験を除くソースでは、`getDirectoryContents`、`getModificationTime`、`setCurrentDirectory`、`removeDirectory` なども使われる。
どれも、使うパッケージは 1 個から 4 個である。

### 今の `System.FilePath` の誤り

29 個のパスで、今ある六つの関数を GHC と比べた。
59 行の出力のうち、12 行が違った。

| 式 | GHC | 今の mimoid |
| --- | --- | --- |
| `takeDirectory "a/b/"` | `"a/b"` | `"a"` |
| `takeDirectory "a/"` | `"a"` | `"."` |
| `takeDirectory "a//b"` | `"a"` | `"a/"` |
| `takeDirectory "//a"` | `"//"` | `"/"` |
| `splitDirectories "//a"` | `["//","a"]` | `["/","a"]` |
| `joinPath ["/","/","a"]` | `"/a"` | `"//a"` |

どれもビルドの誤りにならないので、利用者は気づけない。

### 本物の `filepath` を通す試作

filepath 1.5.4.0 の `System/FilePath/Internal.hs` を前処理し、mimoid で通した。
注釈と空行を除くと、459 行である。
0197 が足す `L.all` などの名前と、`System.Environment` の `getEnv` だけを、手で補った。
ほかの変更は要らなかった。

32 個のパスと、その全ての組について、公開の関数の値を GHC と比べた。
1057 行の出力は、全て一致した。
Windows の規則（`isWindows = True`）でも、1057 行が全て一致した。

コンパイルの `user` 時間は、`takeFileName` だけを使うプログラムで、2.1 秒から 3.0 秒に増えた（3 回ずつ）。
増えた分の多くは構文解析とみられる（推測）。

### GHC の `System.Directory` の結果

| 操作 | 結果 |
| --- | --- |
| `doesDirectoryExist` に、ディレクトリへのリンク、`"d/"`、`""`、壊れたリンク | `True`、`True`、`False`、`False` |
| `doesPathExist` に、壊れたリンク、自分を指すリンク、`"f/"`（`f` はファイル） | どれも `False` |
| 権限の無い親の下のディレクトリに `doesDirectoryExist` | `False` |
| `listDirectory` に、無いパス、ファイル、権限の無いディレクトリ | `does not exist`、`inappropriate type`、`permission denied` |
| `createDirectory` に、既にあるパス、親の無いパス、`""` | `already exists`、`does not exist`、`does not exist` |
| `createDirectoryIfMissing True` に、既にあるディレクトリ、ディレクトリへのリンク、`""` | どれも成功する |
| `createDirectoryIfMissing True` に、ファイル `f`、`f/x` | `already exists`、`inappropriate type` |
| `removeFile` にディレクトリ | macOS では `permission denied` |
| `removeDirectory` に、空でないディレクトリ、ファイル | `unsatisfied constraints`、`inappropriate type` |
| `renameFile` で、元か先がディレクトリ | `inappropriate type`。パスは、ディレクトリのほうになる |
| `canonicalizePath` に、`"nope/a/../b"`、`""`、自分を指すリンク | 無い部分は `..` も含めてそのまま残る。`""` は今のディレクトリ。リンクはそのまま |
| `makeAbsolute` に、`"./d/../d/"`、`"/a/./b"` | `..` は残り、`.` は消える。末尾の `/` は残る |
| `removePathForcibly` に、無いパス、ディレクトリへのリンク、書けない子を持つディレクトリ | 成功する。リンクだけを消し、先は残る。権限を足して消す |
| `removeDirectoryRecursive` にファイル | `inappropriate type` |
| `findExecutable` に、`"/bin/sh"`、`"./nope"`、`""` | `Just "/bin/sh"`、`Nothing`、`Nothing` |
| `PATH` が無いときの `findExecutable` | `does not exist` の例外 |
| `HOME` が無いか空のときの `getHomeDirectory` | 利用者の一覧にある場所 |
| `TMPDIR` が無いか空のときの `getTemporaryDirectory` | `"/tmp"` |
| NUL を含むパス | 例外は `invalid argument`。`doesDirectoryExist` は `False`。`canonicalizePath` は例外にならず、NUL を含むパスを返す |
| `"\xD800"`（符号にできない文字）を含むパス | `doesDirectoryExist`、`doesFileExist`、`doesPathExist` も含めて、`invalid argument` の例外 |
| `copyFile` で、元が無い、先がディレクトリ、先の親 `n` が無い | `does not exist`、`inappropriate type`、`does not exist`。パスは、元、先、`n` になる |
| `copyFile` で、先がシンボリックリンク | リンクが普通のファイルに置き換わり、リンクの先は変わらない |
| 300 文字の名前の `createDirectory` | `invalid argument` |

`pathIsSymbolicLink` は、今の mimoid に、GHC と違う所が二つある。
NUL を含むパスは、GHC では `invalid argument`、mimoid では `does not exist` になる。
ファイルの下のパス（`f/x`）は、GHC では `inappropriate type`、mimoid では `does not exist` になる。

### 作れる成果物

`mimoid-hs` は、Windows の対象を受け付けない。
`--target x86_64-pc-windows-msvc` は、`unknown target triple` になる。
`CPP` の `mingw32_HOST_OS` は、どの対象でも定義されず、`darwin_HOST_OS` が常に定義される（`languages/haskell/src/cpp.rs:48`）。
このため、peg-hs の `WorkDir.hs` では、いつも `System.Posix.Directory` を使う枝が選ばれる。

## 実装すること

### 1. `filepath` のソースを取り込む

filepath 1.5.4.0 の `System/FilePath/Internal.hs` から、次の三つを作る。

| モジュール | 規則 |
| --- | --- |
| `System.FilePath.Posix` | `/` だけを区切りとする |
| `System.FilePath.Windows` | `\` と `/` を区切りとし、ドライブの文字を扱う |
| `System.FilePath` | `System.FilePath.Posix` を再公開する |

どの対象でも、`System.FilePath` は POSIX の規則とする。
Windows の対象が無く、`mingw32_HOST_OS` も定義されないためである。

作りかたは、[ADR 0199](0199-complete-haskell-containers.md) の 1 節と同じにする。
`scripts/import-filepath.sh` が、固定した版の配布物を取得し、SHA-256（`54aa86c432f593273d7b9f607c5b5e0a1628c2674c6f4e3b5a54eb0c83db5caf`）を確かめ、`cpp.rs` で前処理し、注釈を除く。
版権の表示は残し、`languages/haskell/lib/NOTICE` に、版と BSD-3 条項の全文を書く。

今の `languages/haskell/lib/System/FilePath.hs` は、置き換える。
これは [ADR 0135](0135-expand-hs-base-library-for-peg-hs.md) の `System.FilePath` を、GHC と同じ値にする変更である。

### 2. `System.Directory` の関数

次の関数を足す。
Haskell の側の手順は、directory 1.3.8.5 の `System/Directory/OsPath.hs` に合わせ、パスは `String` のまま扱う。

| 段 | 関数 |
| --- | --- |
| 2 | `doesDirectoryExist`、`doesPathExist`、`listDirectory`、`getDirectoryContents`、`createDirectory`、`createDirectoryIfMissing`、`removeFile`、`removeDirectory`、`removeDirectoryRecursive`、`removePathForcibly`、`renameFile`、`renameDirectory`、`renamePath`、`canonicalizePath`、`makeAbsolute`、`makeRelativeToCurrentDirectory`、`getCurrentDirectory`、`setCurrentDirectory`、`withCurrentDirectory`、`getHomeDirectory`、`getTemporaryDirectory`、`findExecutable`、`findExecutables`、`findExecutablesInDirectories`、`exeExtension` |
| 2 | `Permissions` と、その関数（`getPermissions`、`setPermissions`、`emptyPermissions`、`readable`、`setOwnerReadable` など） |
| 3 | `copyFile`、`copyPermissions`、`getFileSize`、`createFileLink`、`createDirectoryLink`、`removeDirectoryLink`、`getSymbolicLinkTarget`、`findFile`、`findFiles`、`findFileWith`、`findFilesWith`、`getXdgDirectory`、`getXdgDirectoryList`、`getAppUserDataDirectory`、`getUserDocumentsDirectory` |

`Permissions` を段 2 に入れるのは、`removePathForcibly` と `findExecutable` が使うためである。

`doesDirectoryExist` と `doesPathExist` は、OS が返すどの失敗でも、パスが NUL を含むときも、`False` を返す。
パスに符号にできない文字があるときだけは、GHC と同じく例外にする。
`doesFileExist` も、この決まりに合わせる。
`findExecutable` は、`PATH` を `splitSearchPath` で分け、順に調べ、最初に見つけたものを返す。
見つけた後のディレクトリは調べない。

`copyFile` は、先と同じディレクトリに一時的なファイルを作り、書き終えてから名前を変える。
途中で失敗しても、先にあったファイルは変わらない。
Haskell の側で書くと、0196 が外した `openBinaryTempFile` が要るので、一つのホスト効果にする。

`System.Posix.Directory` には、`createDirectory :: FilePath -> FileMode -> IO ()` だけを置く。
`FileMode` は、`System.Posix.Types` に置く `CMode` の別名である。
`CMode` は `Word32` を包む `newtype` とし、`Eq`、`Ord`、`Show`、`Num`、`Bits`、`Enum`、`Real`、`Integral` を持つ。
`Show` は、GHC と同じく、`Word32` と同じ `448` の形にする。

`Permissions` と `CMode` の `Read` は、段 3 で足す。
今の mimoid は `deriving Read` を受け付けず、0197 の段 4 がこれを足すためである。

### 3. ホスト効果

ホスト効果は、OS の一つの操作だけを行う。
条件を分ける処理は、Haskell の側に書く。
どれも、宣言の形は、0196 の「型とデータ構造」のホスト効果と同じである。

| 名前 | 引数 | 返す値 | macOS と Linux の関数 |
| --- | --- | --- | --- |
| `rt_path_stat` | パス、リンクをたどるか、欄 | 欄の値 | `stat`、`lstat` |
| `rt_path_access` | パス、調べる権限 | `0` | `access` |
| `rt_path_mkdir` | パス、モード | `0` | `mkdir` |
| `rt_path_unlink` | パス | `0` | `unlink` |
| `rt_path_rmdir` | パス | `0` | `rmdir` |
| `rt_path_rename` | 元、先 | `0` | `rename` |
| `rt_path_chmod` | パス、モード | `0` | `chmod` |
| `rt_path_symlink` | 指す先、リンク | `0` | `symlink` |
| `rt_path_copy` | 元、先 | `0` | `mkstemp`、`read`、`write`、`fchmod`、`rename` |
| `rt_dir_into` | パス、場所、大きさ | 要る長さ | `opendir`、`readdir` |
| `rt_readlink_into` | パス、場所、大きさ | 要る長さ | `readlink` |
| `rt_realpath_into` | パス、場所、大きさ | 要る長さ | `realpath` |
| `rt_cwd_into` | 場所、大きさ | 要る長さ | `getcwd` |
| `rt_chdir` | パス | `0` | `chdir` |
| `rt_home_into` | 場所、大きさ | 要る長さ | `getpwuid_r` |

`rt_path_stat` の欄は、`0` が種類、`1` が大きさ、`2` がモードである。
種類は、`1` がディレクトリとリンクのほか、`2` がディレクトリ、`3` がリンクである。

`into` の付くものは、0196 と同じく、場所が足りなければ書かずに要る長さを返す。
呼ぶ側は、4096 バイトから始め、足りる長さになるまで繰り返す。
`rt_dir_into` は、`.` と `..` も含む全ての名前を、NUL で終えて並べる。
`getDirectoryContents` はそのまま返し、`listDirectory` は `.` と `..` を除く。
二度の呼び出しの間に名前が増えても、もう一度長さを調べるので、途中で切れない。

パスは、0196 のとおり `UTF-8//ROUNDTRIP` でバイト列に変える。
`rt_dir_into` が返す名前も、同じ符号で文字に変える。
UTF-8 でない名前のファイルも、`listDirectory` の結果を使って開ける。

`rt_path_copy` は、どのパスで失敗したかも返す。
元での失敗は番号のまま、先での失敗は番号から `100` を引いた値、先の親での失敗は番号から `200` を引いた値とする。
たとえば、先の親が無ければ `-201` である。
一つの番号だけでは、例外に付けるパスを決められないためである。
どの負の値も、範囲の外なら `-3` と同じに扱う。

パスが NUL を含むときは、ホストを呼ばず、Haskell の側で `invalid argument` の例外にする。
GHC がこの例外を内側で捕まえる関数（`doesDirectoryExist`、`canonicalizePath` など）は、mimoid でも捕まえる。

### 4. 失敗の番号

0196 の表に、次の三つを足す。

| 番号 | 意味 | 例外の種類の `show` | 元の `errno` |
| --- | --- | --- | --- |
| `-12` | 空でない | `unsatisfied constraints` | `ENOTEMPTY` |
| `-13` | 引数が正しくない | `invalid argument` | `EINVAL`、`ENAMETOOLONG`、`ELOOP` |
| `-14` | ディレクトリでない | `inappropriate type` | `ENOTDIR` |

新しいホスト効果は、ほかの `errno` を、0196 の番号に次のように変える。
種類は、GHC の `errnoToIOError` の結果と一致する。

| 番号 | `errno` |
| --- | --- |
| `-1` | `ENOENT` |
| `-2` | `EACCES`、`EPERM`、`EROFS`、`EDQUOT`、`EFBIG` |
| `-4` | `EEXIST` |
| `-5` | `EBUSY`、`ETXTBSY` |
| `-6` | `ENOSPC`、`EMFILE`、`EMLINK` |
| `-7` | `EISDIR` |

表に無い `errno` は `-3` にする。
このため、`EIO` は、GHC の `hardware fault` ではなく `unsupported operation` になる。
`EXDEV`（別の装置への `rename`）も `-3` になり、これは GHC と同じ種類である。

例外は、種類、パス、呼んだ関数の名前を持つ。
GHC の `getDirectoryContents:openDirStream` のような、内側の関数の名前は付けない。
二つのパスを渡す `rename` の失敗では、GHC はパスを持たない例外を投げる。
mimoid は元のパスを付け、リンクを作る関数では、作るリンクのパスを付ける。

`pathIsSymbolicLink` も、この番号と、NUL の決まりに合わせる。
`rt_path_is_symlink` の番号は、C の `shim.c` と、C を使わない実行形式（`aarch64.rs` と `x86_64.rs`）の両方で変える。
`errno` を番号に変える所を共用する `rt_file_size` と `rt_read_file_into` の番号は、変えない。

採択のときに、[ADR 0137](0137-system-directory-and-io-error-for-peg-grammar.md) の `Status:` に、次の置き換えを記録する。

- 「実装すること」の 3 の、`pathIsSymbolicLink` の番号と例外の対応。
- 「実装すること」の 6 の、NUL を含むパスで `-1` を返すことと、`ENOTDIR` と `ENAMETOOLONG` を `-1` にすること。戻り値の表の同じ部分も含む。
- I3 と、その表の、NUL を含むパスを `DoesNotExistError` とする部分。

### 5. 対象ごとの動き

| 対象 | `System.FilePath` | `System.Directory` と `System.Posix.Directory` |
| --- | --- | --- |
| macOS、Linux（C の `shim.c` を使う実行形式） | 動く | 動く |
| `EmitKind::Exe`（emet が使う、C を使わない実行形式） | 動く | 新しいホスト効果に届くと、ビルドの誤り |
| wasm32-wasip1（`Wasi` の設定） | 動く | 新しいホスト効果は `-3` を返す |
| wasm32（`Import` の設定、ライブラリ） | 動く | ホストが渡す関数を使う |
| Windows（`shim.c` の Windows の枝） | 動く（POSIX の規則） | 新しいホスト効果は `-3` を返す |

`EmitKind::Exe`、wasm、Windows の扱いは、0196 が開く関数について決めたものと同じである。
`-3` が返ると、`doesDirectoryExist` と `doesPathExist` は `False`、失敗を例外にする関数は `unsupported operation` の例外になる。
GHC の手順が失敗を捕まえる関数は、その結果になる。
たとえば `findExecutable` は `Nothing`、絶対パスの `canonicalizePath` は `.` などを整えただけのパスを返す。
これは、0137 の I4 が `doesFileExist` について決めた動きにそろう。

`getTemporaryDirectory` は、環境変数だけを読むので、wasm32-wasip1 でも動く。
`getHomeDirectory` は、`HOME` があれば wasm32-wasip1 でも動く。

macOS と Linux で結果が違うのは、`removeFile` にディレクトリを渡したときである。
OS が返す `errno` が違うので、macOS は `permission denied`、Linux は `inappropriate type` になる。
GHC も `errno` から種類を決めるので、mimoid は OS ごとに GHC と同じになる（Linux は、`unlink` の仕様からの推測）。

### 段

| 段 | 内容 | 前に要るもの |
| --- | --- | --- |
| 1 | `filepath` の取り込み。`getSearchPath` を除く | 0197 の段 3 |
| 2 | 「`System.Directory` の関数」の表の、段 2 の行と、`System.Posix.Directory`、`getSearchPath` | 段 1、0190、0196 の段 2 |
| 3 | 「`System.Directory` の関数」の表の、段 3 の行と、`Read` のインスタンス | 段 2、0197 の段 4 |

段 1 で除く `getSearchPath` だけが、0196 の `getEnv` を要る。
これを段 2 に回すと、段 1 は 0190 と 0196 を待たずに、黙って違う値を返す誤りを直せる。

0197 の段 3 の前には、段 2 が構文木を前もって作っている。
そのため、「本物の `filepath` を通す試作」で計った、コンパイルの時間の増えかたは、小さくなる見込みである（推測）。

### 仕様書

[仕様](../specifications.md)に、`System.Directory` の関数の一覧、失敗の番号の三つの行、対象ごとの動きの表を書く。

### ほかの ADR との関係

- 0196 は、`System.Directory` の残りと `System.Posix` を外した。
  この ADR は、そのうちの上の関数を足す。
  番号の表、パスの符号、`into` の決まりは、0196 のものを使う。
- [ADR 0198](0198-complete-haskell-text-and-bytestring.md) の `BS.readFile` などは、変えない。
- `System.Process` と `Control.Concurrent` は、別の ADR で扱う。

## 実装しないこと

- 時刻を扱う関数（`getModificationTime`、`setModificationTime`、`getAccessTime`、`setAccessTime`）と、`copyFileWithMetadata`。
  `UTCTime` が要るので、`System.Directory` を使う全てのプログラムが、[ADR 0202](0202-add-haskell-data-time-and-data-fixed.md) の `Data.Time` も読むことになる。
- `System.Directory.OsPath`、`System.OsPath`。
- `System.Posix.Directory` の、`openDirStream` などの残り。
- `System.Posix.Files` などの、`unix` のほかのモジュール。
- `mimoid-hs` に Windows の対象を足すことと、対象ごとに `mingw32_HOST_OS`、`linux_HOST_OS` を定義すること。
- wasm32-wasip1 で、ディレクトリを読み書きすること。
  0196 が、ファイルを開くことと一緒に外している。

## 型とデータ構造

```haskell
-- System.Directory
data Permissions = Permissions
  { readable, writable, executable, searchable :: Bool }
  deriving (Eq, Ord, Read, Show)

data XdgDirectory     = XdgData | XdgConfig | XdgCache | XdgState
  deriving (Bounded, Enum, Eq, Ord, Read, Show)
data XdgDirectoryList = XdgDataDirs | XdgConfigDirs
  deriving (Bounded, Enum, Eq, Ord, Read, Show)

-- System.Posix.Types
newtype CMode = CMode Word32
type FileMode = CMode
```

`Permissions` の構築子は、GHC と同じく公開しない。

## 不変条件

- I1: `System.FilePath` と `System.FilePath.Windows` の公開の関数は、GHC の filepath 1.5.4.0 と同じ値を返す。
- I2: `System.Directory` の関数が残すファイルの状態は、同じ操作を GHC で行った後と同じである。
- I3: 失敗の例外は、GHC と同じ種類とパスを持つ。ただし、GHC がパスを持たない例外には、渡されたパスを付ける。「失敗の番号」の表に無い `errno` の種類は `unsupported operation` になる。
- I4: `doesDirectoryExist`、`doesPathExist`、`doesFileExist` は、符号にできない文字を含むパスのほかでは、例外を投げない。
- I5: `removePathForcibly` と `removeDirectoryRecursive` は、シンボリックリンクの先を消さない。
- I6: `listDirectory` が返した名前を使うと、UTF-8 でない名前でも、そのファイルを開ける。
- I7: `createDirectory` のモードは、umask を除いた `0777` である。`System.Posix.Directory` の `createDirectory` は、渡されたモードを、作る時から持つ。
- I8: `copyFile` が失敗したとき、先にあったファイルの中身は変わらず、一時的なファイルも残らない。
- I9: 使わないホスト効果は、`host_effects` にも、wasm の読み込みにも現れない。
- I10: ディレクトリを読めない対象でも、「対象ごとの動き」の表のとおりに終わり、成功を偽らない。

| 段 | 入力 | 期待 | 不変条件 |
| --- | --- | --- | --- |
| 1 | `takeDirectory` に `""`、`"/"`、`"a/"`、`"a/b/"`、`"a//b"`、`"//a"` | `"."`、`"/"`、`"a"`、`"a/b"`、`"a"`、`"//"` | I1 |
| 1 | `takeExtension` に `".b"`、`"a."`、`"a.b/c"`、`"a.b.c"` | `".b"`、`"."`、`""`、`".c"` | I1 |
| 1 | `makeRelative "/a" "/a/b"`、`makeRelative "/a" "/ab"`、`makeRelative "/a" "/a"` | `"b"`、`"/ab"`、`"."` | I1 |
| 2 | `doesDirectoryExist` に、ディレクトリ、そのリンク、ファイル、`""`、NUL を含むパス、権限の無い親の下 | `True`、`True`、残りは `False` | I4 |
| 2 | `doesDirectoryExist (map toEnum [0xD800])` | `invalid argument` | I3, I4 |
| 2 | 空のディレクトリ、1 個、1000 個のファイルがあるディレクトリの `listDirectory` | 0 個、1 個、1000 個。`.` と `..` を含まない | I2 |
| 2 | `createDirectoryIfMissing True` に、`"a/b/c"`、もう一度同じパス、`""`、`"k/../m"` | 成功する。最後は `k` と `m` ができる | I2 |
| 2 | `createDirectoryIfMissing False "q/r"`（`q` は無い） | `isDoesNotExistError` | I3 |
| 2 | `createDirectoryIfMissing True` に、ファイル `f`、`"f/x"` | `isAlreadyExistsError`、`inappropriate type` | I3 |
| 2 | `renameFile "nope" "h"`、ファイルからディレクトリへ、ある `h` へ | `isDoesNotExistError`、`inappropriate type`、`h` が置き換わる | I2, I3 |
| 2 | 中に外を指すリンクがあるディレクトリの `removePathForcibly`、`removeDirectoryRecursive` | 外のファイルは残る | I5 |
| 2 | モード `000` の子を持つディレクトリの `removePathForcibly` | 全て消える | I2 |
| 2 | `removePathForcibly "nope"` | 成功する | I2 |
| 2 | `canonicalizePath` に、`"./d/../d/"`、`"nope/a/../b"`、`""`、自分を指すリンク | GHC の結果の表のとおり | I2 |
| 2 | 名前が `61 FF` のファイルを、`listDirectory` で得て `BS.readFile` で読む（Linux） | 中身を読める | I6 |
| 2 | umask `022` の `createDirectory`、`System.Posix.Directory.createDirectory "p" 0o700` | モード `755`、`700` | I7 |
| 2 | `PATH` が `d::d/nope` で、`d/x` が実行できる、`d/f` が実行できない | `findExecutable "x"` は `Just`、`"f"` は `Nothing` | I2 |
| 2 | NUL を含むパス、300 文字の名前の `createDirectory` | `invalid argument` | I3 |
| 2 | `HOME` が `"/h"`、空。`TMPDIR` が `"/x"`、空 | `"/h"`、利用者の一覧の場所。`"/x"`、`"/tmp"` | I2 |
| 3 | 無い元、ディレクトリである先、親 `n` の無い先 `"n/o"` への `copyFile` | `does not exist`、`inappropriate type`、`does not exist`。パスは、元、先、`"n"`。一時的なファイルが残らない | I3, I8 |
| 3 | 実行できるファイルの `copyFile` | 先も実行できる | I2 |
| 2 | `main = putStrLn "a"` の `host_effects` | `rt_path_` と `rt_dir_into` を含まない | I9 |
| 2 | wasm32-wasip1 で、`doesDirectoryExist "/"`、`listDirectory "/"`、`takeBaseName "a/b.c"` | `False`、`unsupported operation`、`"b"` | I10 |

`removeFile` にディレクトリを渡す行は、OS ごとに GHC の結果と比べる。

## 受けいれ条件

- A1: 段 1 の後、「本物の `filepath` を通す試作」の 1057 行の出力が、POSIX と Windows の両方の規則で、GHC と一致する。
- A2: 不変条件の表の入力が、aarch64-apple-darwin と x86_64-unknown-linux-gnu で期待のとおりになる。
- A3: 段 2 の後、ソースを変えない `Golem.Project.Paths` が、`--emit mcor` で通る。
- A4: 段 2 の後、peg-cli の `FileIO` と `Files` のモジュールが、`--emit mcor` で通る。
- A5: 1 万個のファイルがあるディレクトリの `listDirectory` が、GHC の 10 倍以内の時間で終わる（仮の値）。
  結果は `docs/benchmarks/` に記録する。
- A6: 既存の試験が通る。
  今の `System.FilePath` の違う値を期待する試験があれば、GHC の値に直す。

A3 と A4 は、先に要る ADR が全て入った後に確かめる。

## テスト設計

`languages/haskell/tests/adr0212.rs` に、次の試験を置く。

- `adr0212_i1_filepath_matches_ghc`
- `adr0212_i2_directory_operations_match_ghc`
- `adr0212_i3_failures_have_ghc_kinds`
- `adr0212_i4_existence_checks_do_not_throw`
- `adr0212_i5_removal_does_not_follow_links`
- `adr0212_i6_names_that_are_not_utf8_round_trip`
- `adr0212_i7_new_directories_have_the_requested_mode`
- `adr0212_i8_failed_copy_leaves_nothing`
- `adr0212_i9_unused_host_effects_are_absent`
- `adr0212_i10_wasip1_reports_unsupported`

期待する値は、GHC の出力をファイルに置いて比べる。
どの試験も、自分の一時的なディレクトリの中だけで動かす。
macOS のファイルシステムは UTF-8 でない名前を拒むので、I6 は Linux だけで動かす。
権限の試験は、管理者で動かすと失敗しないので、そのときは飛ばしたことを出力に書く。

## トレードオフ

### `filepath` を取り込むか、書き足すか

| 案 | 正しさ | 費用 |
| --- | --- | --- |
| 本物を取り込む（この案） | 試作で全ての値が一致した | コンパイルが約 0.9 秒長くなる |
| 今のものに 6 個を書き足す | 今ある関数の誤りも、一つずつ見つけて直す必要がある | 短い |

今の実装は、六つの関数だけで 12 行の違いを出した。
端の場合が多いモジュールなので、取り込む。

### `System.Directory` を取り込まずに書く

本物の `directory` は、`unix`、`os-string`、`file-io` の上に書かれている。
取り込むと、その三つと、`unix` の多くの C の関数も要る。
手順だけを合わせれば、ホスト効果は 15 個で済む。
代わりに、`directory` の版が上がったときは、手で追う。

### ホスト効果の数

一つの操作に一つの名前を付けたので、名前が 15 個増える。
番号で操作を選ぶ一つのホスト効果にすれば、名前は一つで済む。
しかし、使わない操作も成果物が読み込むので、ホストは全ての操作を用意することになる。

### Windows の規則

Windows の対象が無い今は、`System.FilePath` を POSIX の規則に固定しても、違いは現れない。
対象を足す ADR は、この固定と、`mingw32_HOST_OS` の定義を、同時に変える必要がある。
`System.FilePath.Windows` は、そのときにそのまま使える。

### 一般のコードに役立つか

一般のコードに役立つ。
`System.FilePath` は外部の 157 パッケージのうち 18 個が、`System.Directory` は 17 個が使う。
ファイルを扱う小さなプログラムの多くも、この二つを使う（推測）。

## 参考文献

- [filepath 1.5.4.0](https://hackage.haskell.org/package/filepath-1.5.4.0)
- [directory 1.3.8.5](https://hackage.haskell.org/package/directory-1.3.8.5)
- [ADR 0135](0135-expand-hs-base-library-for-peg-hs.md)
- [ADR 0137](0137-system-directory-and-io-error-for-peg-grammar.md)
- [ADR 0190](0190-check-the-type-of-haskell-exceptions.md)
- [ADR 0196](0196-write-haskell-handles-to-their-own-files.md)
- [ADR 0197](0197-complete-the-general-haskell-modules.md)
- [ADR 0199](0199-complete-haskell-containers.md)
