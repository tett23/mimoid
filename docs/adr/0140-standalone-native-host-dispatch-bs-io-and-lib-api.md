# ADR 0140: ネイティブ単独実行の libc 非依存ホストディスパッチ、Data.ByteString 入出力、および BASE_LIBRARY is_lib ローダ API

Status: proposed

## 文脈

[ADR 0137](0137-system-directory-and-io-error-for-peg-grammar.md) は `System.Directory`（`doesFileExist`, `pathIsSymbolicLink`）を `FrontendHostEffect`（`rt_does_file_exist`, `rt_path_is_symlink`）として追加し、`languages/common/src/cli.rs` の C シム（`shim.c`）経由で実行できるようにした。
しかし、C シムを介さない `EmitKind::Exe` のネイティブ単独実行バイナリではホストディスパッチャが登録されず、最初の `SsaInst::HostCall` で実行時エラー `NATIVE_ERR_HOST_EFFECT = 5` にトラップする。

さらに、`tett23/peg-hs`（`671b3a6e13bb5f19a1448b9944cf271add9ded14`）を `tett23/emet` からコンパイル・実行するには、純粋シンボル不足（[ADR 0139](0139-peg-hs-pure-stdlib-symbols.md)）のほかに 2 つの構造的障壁が残っている。
第一に、`Peg.Grammar.Import.Files` と `Peg.Lsp` が使う `Data.ByteString.{readFile, hGetSome, hPut}` が未実装である。
第二に、`mimoid-hs` の `load_sources` が呼び出し元の渡す全モジュールに `is_lib: false` を設定するため、`BASE_LIBRARY` 由来のモジュール（例: `System.Directory`）を外部からコンパイルすると `prim'doesFileExist` などが予約名エラーで拒否される。

本 ADR は、これら 3 つの課題（C シムや libc スタートアップに依存しない単独実行ホストディスパッチ、`Data.ByteString` 入出力用 `FrontendHostEffect` と Wasm32 フォールバック、`BASE_LIBRARY` モジュールを `is_lib: true` でコンパイルする公開 API）の設計を定める。

## 調査した事項

`mimoid`（`5461df6169866caa2138de9234c82baba53793d2`）と `tett23/peg-hs`（`671b3a6e13bb5f19a1448b9944cf271add9ded14`）の実コードを確認した結果は次のとおりである。

第一に、ネイティブ単独実行のホストディスパッチ未登録を確認した。
`crates/mimoid-native/src/aarch64.rs:4233` の `emit_exe_entry` と `crates/mimoid-native/src/x86_64.rs:4459` の `emit_exe_entry`（および `4556` の `emit_exe_entry_windows`）は、いずれも `__mimoid_set_host_ctx` を呼び出していない。
そのため、`DATA_OFF_HOST_FN`（`crates/mimoid-native/src/lib.rs:960`、オフセット `80`）と `DATA_OFF_HOST_CTX`（`crates/mimoid-native/src/lib.rs:959`、オフセット `72`）が `0` のままとなり、`SsaInst::HostCall`（`aarch64.rs:5898-5907`、`x86_64.rs:6100-6105`）は `NATIVE_ERR_HOST_EFFECT = 5`（`crates/mimoid-native/src/lib.rs:978`）を `DATA_OFF_ERR` に格納して停止する。
`__mimoid_set_host_ctx` の実装本体自体は `is_library || has_host_calls` の条件で既に生成されている（`aarch64.rs:2656-2662`、`x86_64.rs:2746-2753`）。

また、OS ごとの既存システムコール規約の差異も確認した。
Linux AArch64（`aarch64.rs:4325-4344`）と Linux x86_64（`x86_64.rs:4479-4553`）の `EmitKind::Exe` は既に直接システムコール（`svc #0` / `syscall`）のみで動作し、外部ライブラリに依存しない。
一方、Darwin AArch64（`aarch64.rs:828-832, 4324, 4337` および `crates/mimoid-native/src/macho.rs:328-332, 753, 760`）の `EmitKind::Exe` は `LC_LOAD_DYLIB` で `/usr/lib/libSystem.B.dylib` をロードし、`_exit`・`_mmap`・`_write` をインポートしている。
これは macOS がユーザー空間からの直接 `svc` システムコール番号 ABI の安定性を保証していないためである。

第二に、`Data.ByteString` 入出力の参照箇所と既存ランタイム制約を確認した。
`peg-hs` での使用箇所は `packages/peg-grammar/src/Peg/Grammar/Import/Files.hs:70`（`BS.readFile path`）、`packages/peg-lsp/src/Peg/Lsp.hs:57`（`BS.hGetSome input 65536`）、`packages/peg-lsp/src/Peg/Lsp.hs:82`（`BS.hPut output`）の 3 箇所である。
現在の `languages/haskell/lib/System/IO.hs:16` は `data Handle = Stdout | Stderr deriving (Eq, Show)` のみを定義しており、`Stdin` を持たない。
また、`TAG_BYTEARRAY` ヒープオブジェクトは 16 バイトヘッダ `[rc: u32, tag: u32, byte_len: u32, pad: u32]` に続いて 8 バイト境界に揃えたバイト列を格納する（`crates/mimoid-native/src/aarch64.rs:3045-3070`）。
さらに、`SsaInst::HostCall`（`aarch64.rs:5959-5976`）は `ValType::HostOpaque` 以外の戻り値をそのままレジスタで受け取るため、ホスト側から Perceus アロケータを再入呼び出しせずにバイト列を返すには、Haskell 側で確保した `ByteString` バッファをホストへ渡す方式が適している。

第三に、`BASE_LIBRARY` 読み込み時の予約名拒否を確認した。
`languages/haskell/src/program.rs:91` の `pub const BASE_LIBRARY: &[(&str, &str)]` は既に公開されており（83 モジュール、`System.Directory` と `System.IO.Error` を含む）、`compile_program_with_parser_and_options`（`program.rs:893`）も公開されている。
しかし、`load_sources`（`program.rs:628-664`）は呼び出し元が渡したすべての `SourceText` に対して `validate_strict_haskell2010`（637 行目）と `crate::lower::check_reserved_names`（641 行目、`languages/haskell/src/lower.rs:4110-4140`）を適用したうえで `is_lib: false` を設定する（661 行目）。
その結果、呼び出し元が `BASE_LIBRARY` から取り出した `System.Directory`（`languages/haskell/lib/System/Directory.hs:9-10` に `prim'doesFileExist` と `prim'pathIsSymbolicLink` を宣言）を `compile_program_with_parser_and_options` へ渡すと、予約名エラーで失敗する。

なお、`Peg/Lsp.hs:51-53, 83, 90` は `BS.hGetSome` / `BS.hPut` に加えて `hSetBinaryMode`, `hSetBuffering`, `BlockBuffering`, `hFlush`, `hWaitForInput` も参照しているが、これらは本 ADR の対象外（未対応）である。

## 実装すること

### 1. ネイティブ単独実行向けホストディスパッチャ（`crates/mimoid-native/`）

`emit_aarch64_program_with_options` と `emit_x86_64_program_with_options` において、`emit_entry && !host_indices.is_empty()` の場合に内部シンボル `__mimoid_standalone_host_dispatch` を生成し、`emit_exe_entry` の先頭（`main` 呼び出し前）で `DATA_OFF_HOST_CTX = 0` および `DATA_OFF_HOST_FN = __mimoid_standalone_host_dispatch` を設定する。
これにより、C シム（`shim.c`）や C コンパイラによるリンクを一切必要とせず、`EmitKind::Exe` がそのまま `SsaInst::HostCall` を実行できる。

ディスパッチャは libc（`stdio.h` の `FILE*`、`malloc`、C スタートアップ等）に依存しない。
OS ごとの実装境界は次の表のとおりとする。

| ターゲット | 実装方式 | 対応するシステム境界 |
| --- | --- | --- |
| Linux AArch64 | 直接 `svc #0` システムコール | `write` (64), `read` (63), `openat` (56), `close` (57), `newfstatat` (79)（`AT_SYMLINK_NOFOLLOW = 0x100` を含む） |
| Linux x86_64 | 直接 `syscall` 命令 | `write` (1), `read` (0), `openat` (257), `close` (3), `newfstatat` (262)（`AT_SYMLINK_NOFOLLOW = 0x100` を含む） |
| Darwin AArch64 | 既存の `libSystem.B.dylib` から最小の POSIX 関数だけを直接インポート（C シム・libc スタートアップ・`malloc` 不要） | `_write`, `_read`, `_open`, `_close`, `_stat`, `_lstat` |
| Windows x86_64 | 安全な非対応スタブ（後続 ADR で Win32 API 化） | `rt_does_file_exist -> 0`、`rt_path_is_symlink -> -3`、`rt_file_size / rt_read_file_into / rt_hget_some_into / rt_hput_bytes -> -3` |

ディスパッチャはコンパイル時に確定した `host_indices`（`crates/mimoid-native/src/lib.rs:990-1011`）の `(None, op)` エントリごとに `op_id` 分岐を生成する。
`rt_putstr`、`rt_does_file_exist`、`rt_path_is_symlink`、および第 2 節で追加する `ByteString` I/O エフェクト以外の未知の `op_id` が呼ばれた場合は、`*out_err = 1` を設定して `NATIVE_ERR_HOST_EFFECT` で停止させる。
パス文字列（NUL 終端が必要なもの）は 4096 バイト未満ならスタックバッファへコピーし、パス内に NUL バイトを含む場合や空文字列の場合はヒープ割り当てを行わずにエラーコード（`rt_does_file_exist` は `0`、それ以外は `-1`）、4096 バイト以上の場合は `-3`（`rt_does_file_exist` は `0`）を返す。

### 2. `Data.ByteString` 入出力用 `FrontendHostEffect` と `System.IO.Stdin`

`languages/common/src/ir.rs` に次の 4 つのオンデマンド `FrontendHostEffect`（いずれも `eff: None`、`import_module: Some("golem_host")`、`purity: Purity::MutOrHostEffect`、`metered: false`）を追加する。
`languages/haskell/src/lower.rs` では [ADR 0137](0137-system-directory-and-io-error-for-peg-grammar.md) と同様に、`Out` の使用フラグと到達可能性検査によって実際に使われる関数と `host_effects` エントリだけを出力する。

| `op` 名 | 引数（`params`） | 戻り値（`ret`） | 意味と戻り値規約（`i64`） |
| --- | --- | --- | --- |
| `rt_file_size` | `[HeapPtr]`（UTF-8 パス） | `Scalar` | 通常ファイル等のサイズ（`>= 0`）。存在しない/空/NUL 入りは `-1`、権限エラーは `-2`、4096 バイト以上の長大パスや非対応・その他は `-3` |
| `rt_read_file_into` | `[HeapPtr, HeapPtr, Scalar]`（パス, `TAG_BYTEARRAY` バッファ, 最大バイト数） | `Scalar` | 読み込んだバイト数（`>= 0`）。`EINTR` は再試行する。エラー時は `-1` / `-2` / `-3`（4096 バイト以上の長大パスは `-3`） |
| `rt_hget_some_into` | `[Scalar, HeapPtr, Scalar]`（`fd`, `TAG_BYTEARRAY` バッファ, 最大バイト数） | `Scalar` | 読み込んだバイト数（`>= 0`、`0` は EOF）。不正 `fd` は `-1`、権限エラーは `-2`、その他は `-3` |
| `rt_hput_bytes` | `[Scalar, HeapPtr, Scalar]`（`fd`, `TAG_BYTEARRAY` バッファ, 送信バイト数） | `Scalar` | 全バイト書き込み完了で `0`（短書きと `EINTR` をループ処理）。不正 `fd` は `-1`、権限エラーは `-2`、その他は `-3` |

`languages/haskell/lib/System/IO.hs` に `Stdin` コンストラクタと `stdin :: Handle` を追加する（`fd` 対応は `Stdin -> 0`、`Stdout -> 1`、`Stderr -> 2`）。
`languages/haskell/lib/Data/ByteString.hs` に次の 3 関数を追加する。

- `readFile :: FilePath -> IO ByteString`: `prim'fileSize` でサイズを取得し、負値なら `IOException`（`-1` で `DoesNotExistError`、`-2` で `PermissionError`、それ以外で `UnsupportedOperation`）を送出する。`size == 0` なら `empty` を返す。正なら `prim'bytesNew size` で確保して `prim'readFileInto` を呼び、短読みなら `take got buf` を返す。
- `hGetSome :: Handle -> Int -> IO ByteString`: `n <= 0` なら `empty` を返す。`prim'bytesNew n` でバッファを確保して `prim'hGetSomeInto` を呼び、負値なら `IOException`、`got == 0` なら `empty`、それ以外なら `take got buf` を返す。
- `hPut :: Handle -> ByteString -> IO ()`: `len == 0` なら何もしない。`prim'hPutBytes (handleFd h) bs len` を呼び、負値なら `IOException` を送出する。

`languages/common/src/cli.rs` の C シム（`shim.c`）と `languages/common/src/harness.rs` の Node Wasm32 ハーネスにも同じ 4 エフェクトを追加する。
Wasm32 ハーネスでは OS ファイルシステムを許可しない方針（[ADR 0137](0137-system-directory-and-io-error-for-peg-grammar.md)）を維持し、`rt_file_size` と `rt_read_file_into` は `-3n`（`UnsupportedOperation`）を返す。
また、`rt_hget_some_into` は `fd == 0` で `0n`（EOF）を返し、`rt_hput_bytes` は `fd == 1` を `process.stdout`、`fd == 2` を `process.stderr` へ出力して `0n` を返し、それ以外の `fd` は `-1n` を返す。

### 3. `BASE_LIBRARY` を `is_lib: true` でコンパイルする公開 API（`languages/haskell/src/program.rs`, `lib.rs`）

`languages/haskell/src/program.rs` に次の公開関数を追加し、`languages/haskell/src/lib.rs` から再エクスポートする。

```rust
pub fn compile_base_library_module_with_parser_and_options(
    module_name: &str,
    options: &HaskellCompileOptions,
    parser: &crate::lower::CborParserFn,
) -> Result<HaskellCompileOutput, String>
```

この関数は `BASE_LIBRARY` から `module_name` を検索し、見つからなければ `Err("unknown base library module '{module_name}'")` を返す。
見つかった場合は、そのモジュール自身とそれが推移的にインポートするすべての `BASE_LIBRARY` モジュールを `is_lib: true` として読み込み、`validate_strict_haskell2010` と `check_reserved_names` をスキップしたうえで、`compile_loaded_with_options` を実行する。
一方、ユーザーソースを受け取る既存の `compile_program_with_options` および `compile_program_with_parser_and_options` は変更せず、`is_lib: false` と `check_reserved_names` による `prim'*` 予約保護を維持する。

## 実装しないこと

- ユーザー提供の任意ソースに `is_lib: true` を付与するオプションの公開（`prim'*` 予約境界の回避を防ぐため）。
- `System.IO` の `hSetBinaryMode`, `hSetBuffering`, `BlockBuffering`, `hFlush`, `hWaitForInput` の追加（`Peg.Lsp` 完全実行に向けた後続 ADR で扱う）。
- Windows x86_64 単独実行向け Win32 ファイルシステム・標準入出力 API 呼び出しの実装。
- 4096 バイト以上のパスに対する単独実行ディスパッチャ内での動的ヒープ確保（`mmap` 経由の長大パス対応は後続で必要になった際に検討する）。
- Wasm32 環境でのホスト OS ファイルシステムアクセス許可。
- `tett23/emet` 側の変更（`mimoid` 実装後に `emet` 側で取り込む）。

## 型とデータ構造

追加する Haskell 公開シグネチャと Rust 公開 API は次のとおりである。

```haskell
-- System.IO
data Handle = Stdin | Stdout | Stderr deriving (Eq, Show)
stdin :: Handle

-- Data.ByteString
readFile :: FilePath -> IO ByteString
hGetSome :: Handle -> Int -> IO ByteString
hPut     :: Handle -> ByteString -> IO ()
```

```rust
// languages/common/src/ir.rs
pub fn rt_file_size_host_effect() -> FrontendHostEffect;
pub fn rt_read_file_into_host_effect() -> FrontendHostEffect;
pub fn rt_hget_some_into_host_effect() -> FrontendHostEffect;
pub fn rt_hput_bytes_host_effect() -> FrontendHostEffect;

// languages/haskell/src/program.rs（lib.rs から再エクスポート）
pub fn compile_base_library_module_with_parser_and_options(
    module_name: &str,
    options: &HaskellCompileOptions,
    parser: &crate::lower::CborParserFn,
) -> Result<HaskellCompileOutput, String>;
```

## 不変条件

- `I1`: `SsaInst::HostCall` を含む `EmitKind::Exe` バイナリは、C シムなしで実行しても `emit_exe_entry` が `__mimoid_standalone_host_dispatch` を登録するため `NATIVE_ERR_HOST_EFFECT` で停止せず、未知の `op_id` に対してのみ `*out_err = 1` を設定して `NATIVE_ERR_HOST_EFFECT` で停止する。
- `I2`: `rt_file_size`, `rt_read_file_into`, `rt_hget_some_into`, `rt_hput_bytes` を使わないプログラムは、それらを `host_effects` にも Wasm インポートにも含めない。
- `I3`: ネイティブ環境（単独実行 `EmitKind::Exe` および C シム経由）において、`BS.readFile` は空ファイルで `empty`、通常ファイルで正確なバイト列、存在しないパスと空パスと NUL バイト入りパスで `DoesNotExistError`、権限のないファイルで `PermissionError` の `IOException` を送出する。また、`BS.hPut` はバイナリデータ（NUL バイト `0x00` を含む）を欠損なく書き出し、`BS.hGetSome` は `n <= 0` および EOF で `empty` を返す。
- `I4`: Wasm32 環境では `BS.readFile` が `UnsupportedOperation` の `IOException`（`isPermissionError == False`）を送出し、`BS.hGetSome stdin n` が `empty` を返し、`BS.hPut stdout bs` が生バイト列を標準出力へ書き出す。
- `I5`: `compile_base_library_module_with_parser_and_options` は `BASE_LIBRARY` 内のモジュール（`System.Directory` を含む）を `is_lib: true` でコンパイルし `prim'*` 宣言を受理するが、未登録モジュール名を拒否する。また、既存の `compile_program_with_parser_and_options` は引き続きユーザーソース内の `prim'*` 宣言を拒否する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `EmitKind::Exe` で `putStrLn "ok"`、`doesFileExist`、`pathIsSymbolicLink` を実行 | `NATIVE_ERR_HOST_EFFECT` にならず期待出力で終了コード `0` を返す | `I1` |
| `host_effects` が未知の `op` のみの `EmitKind::Exe` | `*out_err = 1` を経由し `NATIVE_ERR_HOST_EFFECT` (`5`) で停止する | `I1` |
| `BS.readFile` 等を使わない `main = putStrLn "ok"` | `host_effects` に `rt_file_size`, `rt_read_file_into`, `rt_hget_some_into`, `rt_hput_bytes` が含まれない | `I2` |
| ネイティブ: 空ファイルとバイナリ（`0x00, 0xFF` を含む）ファイルへの `BS.readFile` | `BS.empty` と一致バイト列を返す | `I3` |
| ネイティブ: 存在しないパス、空文字列 `""`、NUL 入りパス、4096 バイト以上のパスへの `BS.readFile` | `DoesNotExistError`（または長大パスは `UnsupportedOperation`）の `IOException` を送出する | `I3` |
| ネイティブ: 読み取り権限のないファイル（非 root 時）への `BS.readFile` | `PermissionError` の `IOException` を送出する | `I3` |
| ネイティブ: `BS.hGetSome stdin 0`、`BS.hGetSome stdin (-1)`、EOF 時 | いずれも `BS.empty` を返す | `I3` |
| ネイティブ: `BS.hPut stdout (BS.pack [0x41, 0x00, 0x42])` | 標準出力に 3 バイト `41 00 42` が書き出される | `I3` |
| Wasm32: `try (BS.readFile "/tmp/x")`、`BS.hGetSome stdin 16`、`BS.hPut stdout "hi"` | `Left`（`UnsupportedOperation`）、`BS.empty`、標準出力 `"hi"` | `I4` |
| `compile_base_library_module_with_parser_and_options("System.Directory", ...)` | `Ok` を返し、`prim'doesFileExist` が予約名エラーにならない | `I5` |
| `compile_base_library_module_with_parser_and_options("No.Such.Module", ...)` | `Err("unknown base library module 'No.Such.Module'")` を返す | `I5` |
| ユーザーソースで `prim'doesFileExist` を定義して `compile_program_with_parser_and_options` を呼ぶ | 従来どおり `reserved name 'prim'doesFileExist'` エラーで拒否される | `I5` |

## 受けいれ条件

- `A1`: `crates/mimoid-native` および `languages/haskell/tests/adr0140.rs` の全テストが通過し、`#[ignore]` および外部クレート依存の追加がゼロである。
- `A2`: `tett23/emet` 相当の `EmitKind::Exe` 単独実行において、C シム（`shim.c`）なしで `putStrLn`、`doesFileExist`、`pathIsSymbolicLink`、`BS.readFile`、`BS.hGetSome`、`BS.hPut` が動作する。
- `A3`: `tett23/peg-hs` `671b3a6e13bb5f19a1448b9944cf271add9ded14` の `System.Directory` を含む `BASE_LIBRARY` モジュールが `compile_base_library_module_with_parser_and_options` で正常にコンパイルできる。

## テスト設計

次のテストを `crates/mimoid-native/tests/adr0140.rs`（単独実行ディスパッチャ）と `languages/haskell/tests/adr0140.rs`（`ByteString` I/O と `BASE_LIBRARY` ローダ API）に実装する。

- `adr0140_i1_standalone_exe_host_dispatch`: `EmitKind::Exe` で生成したバイナリ（C シム不使用）を実行し、`rt_putstr`, `rt_does_file_exist`, `rt_path_is_symlink` が `NATIVE_ERR_HOST_EFFECT` で停止せず期待結果を返すことを検証する（`I1`）。
- `adr0140_i1_standalone_exe_unknown_op_traps`: 未知の `op` を呼ぶ `EmitKind::Exe` が `NATIVE_ERR_HOST_EFFECT` で停止することを検証する（`I1`）。
- `adr0140_i2_bs_io_host_effects_on_demand`: `Data.ByteString` の入出力を使わないプログラムは 4 つの新規ホストエフェクトを `host_effects` に含めないこと、使うプログラムのみ該当エフェクトを含むことを検証する（`I2`）。
- `adr0140_i3_native_bs_read_file_and_handle_io`: 単独実行と C シム経由の両方で、空ファイル・バイナリファイル（NUL バイト含む）・存在しないパス・空パス・NUL 入りパス・権限なしファイル（非 root 時）への `BS.readFile`、`BS.hGetSome`（`0`, `-1`, EOF）、および `BS.hPut`（バイナリ出力）を検証する（`I3`）。
- `adr0140_i4_wasm32_bs_io_fallback`: Wasm32 で `try (BS.readFile ...)` が `UnsupportedOperation` の `Left`、`BS.hGetSome stdin 16` が `BS.empty`、`BS.hPut stdout` が期待出力になることを検証する（`I4`）。
- `adr0140_i5_compile_base_library_module_api`: `compile_base_library_module_with_parser_and_options` で `System.Directory` がコンパイル成功し、存在しないモジュール名はエラーになり、既存 `compile_program_with_parser_and_options` は引き続きユーザーソース内の `prim'*` を拒否することを検証する（`I5`）。

## トレードオフ

Darwin AArch64 において `libSystem.B.dylib` の `_open`、`_read`、`_write`、`_close`、`_stat`、`_lstat` を直接インポートする方式は、厳密な意味で「完全ゼロダイナミックリンク」ではないが、既存の `macho.rs:753` が既に `libSystem.B.dylib` を必須ロードしているため追加依存はゼロである。
C シム（`shim.c`）、`cc` 呼び出し、C スタートアップ、`malloc` を不要にしつつ、Apple の非保証システムコール番号 ABI 依存を回避できる利点が大きい。

`BS.readFile` を `rt_file_size` と `rt_read_file_into` の 2 段階に分ける案は、`open`〜`read`〜`close` の途中でファイルサイズが増減した場合に厳密なアトミック読込にならない制約がある。
一方、ホスト側から Perceus アロケータを再入呼び出しせずに済み、Wasm32 とネイティブの両方で同一の `FrontendHostEffect` 契約を保てる。
ファイルが縮小して短読みになった場合は `take got buf` で安全に処理できるため、現行ランタイム構造と最も整合する。

`compile_base_library_module_with_parser_and_options` を追加する案は、呼び出し元が独自の `BASE_LIBRARY` 差し替えソースに `is_lib: true` を付けられない制約がある。
しかし、任意の外部入力に `is_lib: true` を許すと `prim'*` 予約検査が形骸化する。
`tett23/emet` が必要としているのは埋め込み済み `BASE_LIBRARY` のコンパイルであるため、モジュール名指定で埋め込み表から引く API の方が安全で最小限である。

## 参考文献

- [ADR 0137: peg-grammar 向け System.Directory と System.IO.Error および IOException 最小対応](0137-system-directory-and-io-error-for-peg-grammar.md)
- `crates/mimoid-native/src/lib.rs:959-960, 978, 990-1011`（`mimoid` `5461df6169866caa2138de9234c82baba53793d2`）
- `crates/mimoid-native/src/aarch64.rs:828-832, 2656-2662, 3045-3070, 4233-4346, 5898-5976`
- `crates/mimoid-native/src/x86_64.rs:2746-2753, 4459-4560, 6100-6105`
- `crates/mimoid-native/src/macho.rs:328-332, 753, 760`
- `languages/common/src/ir.rs:101-145`
- `languages/common/src/cli.rs:100-205`
- `languages/common/src/harness.rs:150-163`
- `languages/haskell/src/program.rs:91, 628-664, 893-904`
- `languages/haskell/src/lower.rs:215-256, 1219-1308, 4110-4140`
- `languages/haskell/lib/System/Directory.hs:1-28` および `languages/haskell/lib/System/IO.hs:1-28`
- `tett23/peg-hs` `671b3a6e13bb5f19a1448b9944cf271add9ded14`: `packages/peg-grammar/src/Peg/Grammar/Import/Files.hs:70`, `packages/peg-lsp/src/Peg/Lsp.hs:49-90`
