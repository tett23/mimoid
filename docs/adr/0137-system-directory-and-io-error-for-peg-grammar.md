# ADR 0137: peg-grammar 向け System.Directory と System.IO.Error および IOException 最小対応

Status: superseded [{"part":"実装すること 2 のうち、`mkIOError` の 3 引数の型","by":["docs/adr/0190-check-the-type-of-haskell-exceptions.md"],"kind":"replace"},{"part":"実装すること 3 の、`pathIsSymbolicLink` の番号と例外の対応","by":["docs/adr/0212-complete-haskell-directory-and-filepath.md"],"kind":"replace"},{"part":"実装すること 6 と戻り値の表の、NUL を含むパスで `-1` を返すことと、`ENOTDIR` と `ENAMETOOLONG` を `-1` にすること","by":["docs/adr/0212-complete-haskell-directory-and-filepath.md"],"kind":"replace"},{"part":"I3 とその表の、NUL を含むパスを `DoesNotExistError` とする部分","by":["docs/adr/0212-complete-haskell-directory-and-filepath.md"],"kind":"replace"}]

## 文脈

[ADR 0135](0135-expand-hs-base-library-for-peg-hs.md) は `peg-hs` の純粋および準純粋モジュールを `mimoid-hs` の `BASE_LIBRARY`（`languages/haskell/src/program.rs:91-260`）へ追加した。
しかし、[ADR 0135](0135-expand-hs-base-library-for-peg-hs.md) は OS ファイルシステム操作を伴う `System.Directory` と `System.IO.Error` を除外対象として残した。

その結果、`tett23/emet` から `tett23/peg-hs` の `peg-grammar` を `lang = "haskell"` 依存として取り込む際に、`Peg/Grammar/Import/Files.hs` が参照する `System.Directory`（`doesFileExist`、`pathIsSymbolicLink`）と `System.IO.Error`（`isPermissionError`）および `Control.Exception`（`IOException`、`try`）が不足している。
本 ADR は、`mimoid` コアコンパイラ（`crates/`）および MSSA バイナリ形式を変更せずに、`FrontendHostEffect` を用いてこれらを最小構成で実装する仕様を定める。
あわせて、OS ファイルシステムを持たない Wasm32 環境での安全なフォールバック動作と、[ADR 0135](0135-expand-hs-base-library-for-peg-hs.md) I2 のうち `System.Directory` と `System.IO.Error` の除外を更新する方針を定める。

## 調査した事項

`tett23/peg-hs` の `packages/peg-grammar/src/Peg/Grammar/Import/Files.hs` を確認したところ、不足しているインポートとシンボルは次の 3 モジュールに限られていた。

- `Control.Exception`（`Files.hs:21`）: `IOException`、`try`（`Files.hs:70-73`、`Files.hs:78` で使用）
- `System.Directory`（`Files.hs:29`）: `doesFileExist`（`Files.hs:66` で使用）、`pathIsSymbolicLink`（`Files.hs:78` で使用）
- `System.IO.Error`（`Files.hs:31`）: `isPermissionError`（`Files.hs:72` で使用）

現在の `mimoid-hs` 実装を確認した結果は次のとおりである。

- `languages/haskell/src/program.rs:91-260` の `BASE_LIBRARY` には `System.Directory` と `System.IO.Error` が未登録である。
- `languages/haskell/lib/Control/Exception.hs:1-68` は `ErrorCall`、`SomeException`、`SomeAsyncException`、`Exception`、`catch`、`throwIO`、`throw`、`evaluate`、`onException` のみを公開しており、`IOException`、`IOErrorType`、および `try` を持たない。
- `languages/haskell/lib/Prelude.hs:27` は `type FilePath = String` を定義済みである。
- `languages/haskell/src/lower.rs:1009-1095` の `prim_arity` と `io_helper` は、`prim'` 予約組み込みを `FrontendHostEffect`（`languages/common/src/ir.rs:103-114` の `rt_putstr_host_effect` と同様の `golem_host` 名前空間）へ下ろす仕組みを持つ。
- `crates/mimoid-wasm/src/wasm.rs:210-262` の `collect_wasm_host_imports` は、到達可能な `SsaInst::HostCall` だけを Wasm インポートとして出力する。
- `crates/mimoid-native/src/lib.rs:990-1011` の `collect_host_indices` は、`program.host_effects` の登録順に `op_id`（0 から始まる連番）を割り当てる。
- `languages/common/src/cli.rs:108-119` のネイティブリンク用 C シム（`shim.c`）の `host_dispatch` は、現在 `op_id` を無視して `rt_putstr` のみを処理している。
- `languages/common/src/harness.rs:150-157` の Node 実行ハーネスは、`golem_host.rt_putstr` のみを提供している。

## 実装すること

1. **`Control.Exception` への `IOErrorType`、`IOException`、`try` の追加**（`languages/haskell/lib/Control/Exception.hs`）:
   - `IOErrorType`（`DoesNotExistError`、`PermissionError`、`UnsupportedOperation`、`UserError`）と `IOException` を定義し、`Eq`・`Show`・`Exception` インスタンスを実装する。
   - `try :: Exception e => IO a -> IO (Either e a)` を `catch` の上に実装して公開する。
2. **`System.IO.Error` の追加**（`languages/haskell/lib/System/IO/Error.hs`）:
   - `type IOError = IOException` を公開する。
   - `IOErrorType (..)`、`isPermissionError :: IOError -> Bool`、`isDoesNotExistError :: IOError -> Bool`、`mkIOError :: IOErrorType -> String -> Maybe String -> IOError`、および `ioError :: IOError -> IO a` を実装する。
3. **`System.Directory` の追加**（`languages/haskell/lib/System/Directory.hs`）:
   - `prim'doesFileExist :: String -> IO Int` と `prim'pathIsSymbolicLink :: String -> IO Int` を宣言する。
   - `doesFileExist :: FilePath -> IO Bool` は戻り値 `1` を `True`、それ以外を `False` として返す。
   - `pathIsSymbolicLink :: FilePath -> IO Bool` は戻り値 `1` を `True`、`0` を `False` とし、`-1` で `DoesNotExistError`、`-2` で `PermissionError`、それ以外の負値で `UnsupportedOperation` の `IOException` を `throwIO` で送出する。
4. **`BASE_LIBRARY` への登録**（`languages/haskell/src/program.rs`）:
   - `System.Directory` と `System.IO.Error` をアルファベット順で `BASE_LIBRARY` に登録する。
5. **オンデマンドのホストエフェクト下ろし**（`languages/common/src/ir.rs`、`languages/haskell/src/lower.rs`）:
   - `languages/common/src/ir.rs` に `rt_does_file_exist_host_effect` と `rt_path_is_symlink_host_effect` を追加する。いずれも `golem_host` モジュール、引数 1 個（`HeapPtr`: UTF-8 文字列）、戻り値 `Scalar`（`i64`）、`Purity::MutOrHostEffect` とする。
   - `languages/haskell/src/lower.rs` の `prim_arity` と `io_helper` に `doesFileExist` と `pathIsSymbolicLink`（各アリティ 1）を追加する。
   - `Out` に使用フラグ（`uses_does_file_exist`、`uses_path_is_symlink`）を持たせ、実際に参照された場合のみヘルパ関数（`_hs_io_does_file_exist`、`_hs_io_path_is_symlink`）と対応する `host_effects` エントリを出力する。これにより、両関数を使わない既存プログラムの生成物と Wasm インポート集合を一切変えない。
6. **ネイティブ C シムの `op_id` ディスパッチ対応**（`languages/common/src/cli.rs`）:
   - `compile_to_host_native_exe` が生成する `shim.c` の `host_dispatch` を、`module.host_effects` の登録順（`op_id`）に応じて分岐するように変更する。
   - `rt_does_file_exist` はパス中の NUL バイトを拒否して `0` を返し、それ以外は `stat` で通常ファイル（シンボリックリンク経由を含む）なら `1`、存在しない・ディレクトリ・壊れたシンボリックリンク・権限エラー等なら `0` を返す。
   - `rt_path_is_symlink` はパス中の NUL バイトを拒否して `-1` を返す。POSIX 環境では `lstat` を呼び出し、シンボリックリンクなら `1`、それ以外なら `0` を返す。失敗時は `errno` に応じて `EACCES`/`EPERM` を `-2`、`ENOENT`/`ENOTDIR`/`ENAMETOOLONG` を `-1`、その他を `-3` として返す。Windows（`_WIN32`）では `-3` を返す。
7. **Wasm32 テストハーネスの安全な非対応スタブ**（`languages/common/src/harness.rs`）:
   - `golem_host` オブジェクトに `rt_does_file_exist`（常に `0n` = `False` を返す）と `rt_path_is_symlink`（常に `-3n` = `UnsupportedOperation` を返す）を追加する。
8. **既存テストの更新と ADR 0137 テストの追加**:
   - `languages/haskell/tests/adr0135.rs` を更新し、[ADR 0135](0135-expand-hs-base-library-for-peg-hs.md) I2 の OS ファイルシステムモジュール除外が本 ADR で置き換えられたことを反映する（`docs/adr/0135-expand-hs-base-library-for-peg-hs.md` 本体は変更しない）。
   - `languages/haskell/tests/adr0137.rs` を追加する。

## 実装しないこと

- `crates/mimoid-ir`、`crates/mimoid-native`、`crates/mimoid-wasm` などコアコンパイラと MSSA バイナリ形式の変更。
- `System.Directory` や `System.IO.Error` の全 API の網羅（`doesFileExist`、`pathIsSymbolicLink`、`IOError`、`IOErrorType`、`isPermissionError`、`isDoesNotExistError`、`mkIOError`、`ioError` を対象とする）。
- `Data.ByteString.readFile` および `Data.Text.IO.readFile` の追加（本 ADR は `tett23/emet ADR 0117` が要求する `System.Directory` と `System.IO.Error` およびその前提となる `Control.Exception` 拡張に限定する）。
- Wasm32 ターゲットにおけるホスト OS ファイルシステムへのアクセス許可。

## 型とデータ構造

追加する公開型とホストエフェクト戻り値コードは次のとおりである。

```haskell
-- Control.Exception
data IOErrorType
  = DoesNotExistError
  | PermissionError
  | UnsupportedOperation
  | UserError
  deriving (Eq, Show)

data IOException = IOException IOErrorType String String (Maybe String)
  deriving (Eq, Show)

try :: Exception e => IO a -> IO (Either e a)

-- System.IO.Error
type IOError = IOException

isPermissionError :: IOError -> Bool
isDoesNotExistError :: IOError -> Bool
mkIOError :: IOErrorType -> String -> Maybe String -> IOError
ioError :: IOError -> IO a

-- System.Directory
doesFileExist :: FilePath -> IO Bool
pathIsSymbolicLink :: FilePath -> IO Bool
```

ホストエフェクト `golem_host.rt_does_file_exist` および `golem_host.rt_path_is_symlink` の戻り値規約（`i64`）は次のとおりである。

| 戻り値 | `rt_does_file_exist` の意味 | `rt_path_is_symlink` の意味 |
| --- | --- | --- |
| `1` | 通常ファイルとして存在する（`True`） | シンボリックリンクである（`True`） |
| `0` | それ以外（`False`） | シンボリックリンクではない（`False`） |
| `-1` | （使用しない） | 存在しない・不正パス（`DoesNotExistError`） |
| `-2` | （使用しない） | 権限エラー（`PermissionError`） |
| `-3` | （使用しない） | 非対応環境・その他（`UnsupportedOperation`） |

## 不変条件

- `I1`: `System.Directory` と `System.IO.Error` は `BASE_LIBRARY` に登録され、`Control.Exception`（`IOException`, `try`）と合わせて `StrictHaskell2010` の下でコンパイルおよび型検査を通過する。
- `I2`: `System.Directory` を使わないプログラムは、`rt_does_file_exist` および `rt_path_is_symlink` を `host_effects` にも Wasm インポートにも含めない。
- `I3`: ネイティブ環境において、`doesFileExist` は通常ファイルおよび通常ファイルへのシンボリックリンクで `True`、ディレクトリ・存在しないパス・壊れたシンボリックリンク・NUL バイトを含むパスで `False` を返す。`pathIsSymbolicLink` は有効および壊れたシンボリックリンクで `True`、通常ファイルとディレクトリで `False`、存在しないパスと NUL バイトを含むパスで `DoesNotExistError`、権限のないディレクトリ配下（非 root 時）で `PermissionError` の `IOException` を送出する。
- `I4`: `System.IO.Error.isPermissionError` は `PermissionError` の `IOError` に対してのみ `True` を返し、他の `IOErrorType` に対して `False` を返す。Wasm32 環境では `doesFileExist` が `False` を返し、`pathIsSymbolicLink` が `isPermissionError` が `False` となる `UnsupportedOperation` の `IOException` を送出する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `import System.Directory`、`import System.IO.Error`、`import Control.Exception (IOException, try)` を持つモジュール | エラーなしでコンパイル通過する | `I1` |
| `System.Directory` を使わない `main = putStrLn "ok"` | `host_effects` が `["rt_putstr"]` のみである | `I2` |
| ネイティブ: 通常ファイル、通常ファイルへの symlink | `doesFileExist` が `True` | `I3` |
| ネイティブ: 空文字列 `""`、存在しないパス、ディレクトリ、壊れた symlink、NUL バイト入りパス | `doesFileExist` が `False` | `I3` |
| ネイティブ: 有効 symlink、壊れた symlink | `pathIsSymbolicLink` が `True` | `I3` |
| ネイティブ: 通常ファイル、ディレクトリ | `pathIsSymbolicLink` が `False` | `I3` |
| ネイティブ: 存在しないパス、NUL バイト入りパス | `pathIsSymbolicLink` が `DoesNotExistError` の `IOException` を送出する | `I3` |
| ネイティブ: 権限のないディレクトリ配下のパス（非 root 実行時） | `pathIsSymbolicLink` が `PermissionError` の `IOException` を送出する | `I3` |
| `mkIOError PermissionError ...` / `DoesNotExistError` / `UnsupportedOperation` / `UserError` | `isPermissionError` が `True` / `False` / `False` / `False` | `I4` |
| Wasm32: `doesFileExist "/tmp"`、`try (pathIsSymbolicLink "/tmp")` | `False`、`Left e`（`UnsupportedOperation`、`isPermissionError e == False`） | `I4` |

## 受けいれ条件

- `A1`: `languages/haskell/tests/adr0137.rs` および `languages/haskell/tests/adr0135.rs` を含むテストがすべて通過し、外部クレート依存の追加と `#[ignore]` がゼロである。
- `A2`: `peg-hs` の非 `Cbor.Direct` パッケージの外部 `import` のうち、`System.Directory` と `System.IO.Error` を含むすべてのモジュールが `BASE_LIBRARY` 上で解決できる。

## テスト設計

`languages/haskell/tests/adr0137.rs` に次のテストケースを実装する。

- `adr0137_i1_base_library_registration_and_compile`: `System.Directory`（`doesFileExist`, `pathIsSymbolicLink`）、`System.IO.Error`（`IOError`, `isPermissionError`, `isDoesNotExistError`, `mkIOError`, `ioError`）、および `Control.Exception`（`IOException`, `try`）をインポートしたモジュールが `StrictHaskell2010` でコンパイル通過することを検証する（`I1`）。
- `adr0137_i2_host_effects_emitted_only_when_used`: `System.Directory` を使わないモジュールは `rt_does_file_exist` と `rt_path_is_symlink` を `host_effects` に含めないこと、使うモジュールのみ該当するエフェクトを含むことを検証する（`I2`）。
- `adr0137_i3_native_filesystem_queries`: 一時ディレクトリに通常ファイル、サブディレクトリ、有効 symlink、壊れた symlink、および（非 root 時）`chmod 000` ディレクトリを作成し、ネイティブ実行ファイルで `doesFileExist` と `pathIsSymbolicLink` の各境界（空文字列と NUL バイト入りパスを含む）と `IOException` 種別を検証する（`I3`）。
- `adr0137_i4_io_error_predicates_and_wasm32_fallback`: `isPermissionError` と `isDoesNotExistError` および `try`/`ioError` の往復を Wasm32・ネイティブの両方で検証し、さらに Wasm32 で `doesFileExist` が `False`、`try (pathIsSymbolicLink ...)` が `UnsupportedOperation` の `Left`（`isPermissionError == False`）になることを検証する（`I4`）。

`languages/haskell/tests/adr0135.rs` は次のとおり更新する。

- `adr0135_i2_low_level_cbor_direct_and_os_fs_modules_rejected`: [ADR 0132](0132-support-ghc-io-and-cbor-direct-for-parser-speedup.md) と本 ADR により除外モジュールがすべて解消されたため、`System.Directory` と `System.IO.Error` が `BASE_LIBRARY` に含まれ、未登録モジュール（例: `System.Directory.NonExistent`）は引き続き `unknown module` で拒否されることを検証する。
- `adr0135_a2_peg_hs_non_direct_imports_resolved`: `System.Directory` と `System.IO.Error` のフィルタを外し、全外部モジュールが解決されることを検証する（`A2`）。

## トレードオフ

`PrimOp` ではなく `FrontendHostEffect` を採用することで、MSSA バイナリ形式と AArch64 / x86_64 / Wasm32 の各バックエンド（`crates/`）への変更を回避できる。
また、OS 差異が大きい `struct stat` のフィールドレイアウトをバックエンドのアセンブラに直書きせず、ネイティブ C シムの標準ヘッダ `<sys/stat.h>` と `<errno.h>` に委ねられる。
一方で、`StaticLib` や `SharedLib` を独自ホストへ組み込む場合、そのホストが `golem_host.rt_does_file_exist` と `golem_host.rt_path_is_symlink` を提供する必要があるが、これらを使わないプログラムでは `host_effects` にも Wasm インポートにも出力されないため既存ホストとの互換性は保たれる。

## 参考文献

- [ADR 0132: GHC.IO および Peg.Runtime.Cbor.Direct 経路のサポートによるパーサー高速化](0132-support-ghc-io-and-cbor-direct-for-parser-speedup.md)
- [ADR 0135: peg-hs の純粋および準純粋パッケージ向け mimoid-hs BASE_LIBRARY 拡充と低水準 GHC/FFI 境界の分離](0135-expand-hs-base-library-for-peg-hs.md)
- `tett23/emet ADR 0117`: `docs/adr/0117-mimoid-system-directory-io-error-for-peg-grammar.md`
- `tett23/peg-hs`: `packages/peg-grammar/src/Peg/Grammar/Import/Files.hs:21, 29, 31, 66, 70-78`
- `languages/haskell/src/program.rs:91-260`
- `languages/haskell/lib/Control/Exception.hs:1-68`
- `languages/haskell/lib/Prelude.hs:27`
- `languages/haskell/src/lower.rs:1009-1095`
- `languages/common/src/ir.rs:103-114`
- `languages/common/src/cli.rs:108-119`
- `languages/common/src/harness.rs:150-157`
- `crates/mimoid-wasm/src/wasm.rs:210-262`
- `crates/mimoid-native/src/lib.rs:990-1011`
