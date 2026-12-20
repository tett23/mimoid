# ADR 0155: Mach-O `__DATA` と `__DATA_CONST` の動的セグメントサイズ化およびライブラリ境界での大規模モジュール向けスタック確保

Status: accepted-pending

## 文脈

`tett23/emet` の `tett23/emet ADR 0118`（`peg-hs` コアパッケージの E2E 統合）では、`emet` `eeca5b7bbc5c82ed0328b46f33b805802e097bfc` 上の `.worktrees/impl-adr-0118`（`CombinedHaskellProgram`）と `mimoid` `984a8d4ea05daf28fe8030482c9717351fd33402`、および `peg-hs` `758ba17ac10421e1ed44ac19466b00e566a635e8` を組み合わせて検証した。
この構成では、`peg-runtime`、`peg-grammar`、`peg-codegen`（`Peg.Codegen.Rust` を含む）、および `peg-lsp` 純粋部（`Interpret`、`Json`、`JsonParser`、`Rpc`）が `emet check` を終了コード `0` で通過し、`wasm32-wasip1`（`ulimit -s 65520` と `wasmtime`）でも `parseGrammar`、`check`、`Peg.Lsp.Interpret.interpreted`、および `Peg.Codegen.generateFromSource` が動作した。
また、生成パーサ `MiniCalc.hs` と `peg-runtime` の組み合わせは、既定スタック上で `check`、ネイティブ実行形式、および `wasm32-wasip1` のすべてが終了コード `0` かつ標準出力 `4202` で完了した。

しかし、4 パッケージを結合した大規模バイナリに対しては、2 件の `mimoid` 側の制約だけが残り、`tett23/emet ADR 0118` の完了を妨げている。
第 1 の制約は、Mach-O 出力の `__DATA` セグメントおよび `__DATA_CONST` セグメントのサイズが `PAGE_SIZE`（`0x4000`、`16,384` バイト）に固定されており、`21,032` バイトの `__data` セクションを持つ結合バイナリが `dyld` のロード時に異常終了することである。
第 2 の制約は、既定のスレッドスタック（macOS と Linux の `8 MiB`）上で `mimoid` バックエンドが大規模結合モジュール（`core_funcs=3861`、`ssa_funcs=13708`、`mcor_bytes=3,531,805 B`）をコンパイルするとスタックオーバーフローを起こすことである。

そこで本 ADR（ベースコミット `984a8d4ea05daf28fe8030482c9717351fd33402`）は、`crates/mimoid-native/src/macho.rs` における `__DATA` と `__DATA_CONST` のセグメントサイズおよび複数ページ chained fixups の動的計算と、`src/lib.rs` のライブラリ境界における既定コンパイルスタックの確保を定める。

## 調査した事項

`tett23/mimoid` `984a8d4ea05daf28fe8030482c9717351fd33402` の実コードと `tett23/emet ADR 0118` の実行結果を確認した事項は次のとおりである。

### 1. Mach-O 出力の固定セグメントサイズと chained fixups

`crates/mimoid-native/src/macho.rs` の `emit_macho_image`（326 行目以降）では、`PAGE_SIZE` を `0x4000`（24 行目）と定義している。
そのうえで、378 行目から 385 行目は次のように `data_const_seg_size` と `data_seg_size` を `PAGE_SIZE` に固定している。

- `let got_size = imports.len() * 8;`（379 行目）
- `let data_const_seg_size = PAGE_SIZE;`（380 行目）
- `let data_off = data_const_off + data_const_seg_size;`（382 行目）
- `let data_seg_size = PAGE_SIZE;`（383 行目）
- `let linkedit_off = data_off + data_seg_size;`（385 行目）

一方、セクションヘッダ側は動的サイズをそのまま記録している。
`__got` セクション（608 行目から 620 行目）は `got_size as u64`（614 行目）を、`__data` セクション（638 行目から 650 行目）は `obj.data_size.max(8) as u64`（644 行目）を書き出している。
そのため、`obj.data_size` が `16,384` バイトを超える結合 4 パッケージのバイナリ（`.data = 21,032 B`）では、実行時に `dyld[61742]: section '__data' end address 0x100B61228 is beyond containing segment's end address 0x100B60000` で異常終了した（終了コード `134`）。
同様に、`imports.len()` が `2,048` を超えて `got_size` が `16,384` バイトを超えると、`__got` セクションも `__DATA_CONST` セグメント境界を越える。

さらに、chained fixups の構築処理にも 1 ページ前提の固定値が存在する。
`build_chained_fixups`（932 行目から 988 行目）は `seg_info_len = 24usize`（941 行目）、`page_count = 1`（980 行目）、および `page_start[0] = 0`（981 行目）を固定で書き出している。
また、GOT のバインド値を埋めるループ（775 行目から 779 行目）は、`imports.len()` 全体を一本のチェーンとして `next = 2` で連結しており、ページ境界でチェーンを切っていない。

これに対し、`emit_macho_image` 内の後続レイアウト計算はすでに `data_const_seg_size` と `data_seg_size` から動的に導出されている。
具体的には、`data_const_vm`、`data_vm`、`linkedit_vm`（390 行目から 392 行目）、`fixups_off`（455 行目）、`exports_off`（456 行目）、`symoff`（462 行目）、`indirectsymoff`（483 行目）、`stroff`（485 行目）、`codesig_off`（486 行目）、`linkedit_file_size`（499 行目）、`linkedit_vm_size`（500 行目）、および `build_adhoc_codesig(&out[..codesig_off], ...)`（822 行目から 829 行目）がいずれも動的オフセットを参照している。
488 行目と 997 行目の `div_ceil(4096)` は CodeDirectory のハッシュページサイズ（`4 KiB`）であり、VM ページサイズ（`16 KiB`）とは独立している。
`Aarch64AdrpAddPage21`（414 行目から 421 行目）の `adrp` と `add` パッチも `±4 GiB` の範囲を扱える。

### 2. ほかのオブジェクト形式とリンカの状況

リンカ経路の `crates/mimoid-native/src/linker/macho_link.rs` は、213 行目から 214 行目および 239 行目から 248 行目で、`data_const_seg_size`、`data_seg_filesz`、および `data_seg_vmsz` をすでに `align_up(..., PAGE_SIZE)` で計算している。
ただし、同ファイルの `build_chained_fixups`（735 行目から 788 行目）は 779 行目と 780 行目で `page_count = 1` と `page_start[0] = 0` を固定している。

ELF 出力の `crates/mimoid-native/src/elf.rs` は、`emit_elf_exe`（55 行目、116 行目から 126 行目）で `data_len = obj.data_size.max(8)` を `PT_LOAD(RW)` の `p_filesz` と `p_memsz` の双方に渡し、`emit_elf_so`（256 行目から 259 行目、338 行目から 348 行目）で `rw_end - data_off` を渡しており、固定ページ上限はない。
Windows 向けには `pe.rs` は存在せず、再配置可能オブジェクトのみを出力する `crates/mimoid-native/src/coff.rs`（285 行目）が `.bss` の `size_of_raw_data` に `obj.data_size.max(8)` をそのまま設定している。

### 3. 既定スタックでのオーバーフローと既存のスタック運用

`tett23/emet ADR 0118` の検証では、4 パッケージ結合モジュール（`core_funcs=3861`、`ssa_funcs=13708`、`mcor_bytes=3,531,805 B`）に対する `emet build` が、`aarch64-apple-darwin` と `wasm32-wasip1` の双方（debug と release の双方）で `thread 'main' has overflowed its stack` により終了コード `134` で停止した。
同じ入力に対する `--emit mcore-ir` は既定スタックで成功した。
`ulimit -s 65520` を設定して `emet build` を実行すると両ターゲットともコンパイルに成功し、計測された所要時間は `typecheck` が `39.9s`、`thunk_transforms` が `6.8s`、`simplify_core` が `7.9s`、合計約 `56s` であった。

`mimoid` ワークスペースの `Cargo.toml` および `crates/mimoid-ir/Cargo.toml` は外部クレート依存を持たない。
そのため、既存の言語ドライバ `languages/common/src/cli.rs`（483 行目から 498 行目）は、外部クレートを使わずに `std::thread::Builder::new().stack_size(COMPILE_STACK_BYTES)`（`COMPILE_STACK_BYTES = 512 * 1024 * 1024`）でワーカーを確保している。
一方、ライブラリ公開エントリポイントの `compile_mcore_binary`（`src/lib.rs:123`）と `compile_frontend_core`（`src/lib.rs:139`）は呼び出し元のスレッドスタック上で直接実行されるため、埋め込み利用側（`emet` 等）が既定 `8 MiB` のまま呼び出すと上限に達する。

バックエンド内の主な再帰走査箇所として、次の関数を確認した。

- `crates/mimoid-ir/src/mcore/simplify.rs`: `rewrite_bottom_up`（1895 行目から 1901 行目、1710 行目の `map_expr_children` を再帰呼び出し）および `simplify_core`（1080 行目）
- `crates/mimoid-ir/src/mcore/thunk.rs`: `sink_conditional_thunks`（15 行目から 33 行目、`rewrite_bottom_up` と 50 行目の `sink_single_thunk_inner` を呼び出し）および `strictify_thunks_with_demand`（744 行目から 789 行目、`rewrite_bottom_up` と 791 行目の `unforce_var` を呼び出し）
- `crates/mimoid-ir/src/mssa/lower.rs`: `lower_val_expr`（2792 行目）および `lower_tail_expr`（1906 行目）

なお、結合 4 パッケージで実際に最初にオーバーフローしたフレームのスタックトレースは、本 ADR 起案時点では未確認である。
そのため、本 ADR は特定の単一関数が原因であるとは断定しない。

## 実装すること

### 1. Mach-O `emit_macho_image` の動的セグメントサイズ化

`crates/mimoid-native/src/macho.rs:380` と `383` の固定代入を、次の `align_up(..., PAGE_SIZE)` 計算へ置き換える。

```rust
let data_const_seg_size = align_up(got_size.max(8), PAGE_SIZE);
let data_seg_size = align_up(obj.data_size.max(8), PAGE_SIZE);
```

`data_const_seg_size` と `data_seg_size` は、それぞれ `__DATA_CONST`（600 行目と 602 行目）および `__DATA`（631 行目と 633 行目）の `vmsize` と `filesize` の双方へ渡す。
後続の `data_off`、`linkedit_off`、各 `vmaddr`、`codesig_off`、および `linkedit_vm_size` の計算式は既存の動的計算を維持する。
`got_size <= PAGE_SIZE` かつ `obj.data_size <= PAGE_SIZE` のとき、両セグメントサイズは従来どおり `PAGE_SIZE`（`0x4000`）となる。

### 2. Mach-O `build_chained_fixups` の複数ページ対応

`data_const_seg_size` が複数ページになる場合に備え、`crates/mimoid-native/src/macho.rs` の `build_chained_fixups`（932 行目から 988 行目）と GOT バインド書き込み（775 行目から 779 行目）を複数ページ対応へ拡張する。
1 ページあたりの GOT エントリ数を `GOT_SLOTS_PER_PAGE = PAGE_SIZE / 8`（`2,048`）とする。
`page_count` は `data_const_seg_size / PAGE_SIZE` とし、`seg_info_len` は `align_up(22 + page_count * 2, 4)` とする（`page_count == 1` のとき従来と同じ `24` バイトとなる）。
`page_start[p]` には、`p * GOT_SLOTS_PER_PAGE < imports.len()` のとき `0`、それ以外のとき `0xFFFF`（`DYLD_CHAINED_PTR_START_NONE`）を書き込む。
GOT バインド値の連結ループ（775 行目から 779 行目）は、ページ末尾 `(idx + 1) % GOT_SLOTS_PER_PAGE == 0` または `idx + 1 == imports.len()` のとき `next = 0`、それ以外のとき `next = 2` を書き込む。

### 3. ライブラリ境界でのコンパイル用スタック確保

`src/lib.rs` にヘルパ関数 `run_with_compile_stack<T, F>(f: F) -> T`（`F: FnOnce() -> T + Send`、`T: Send`）を追加し、`compile_mcore_binary`（123 行目）および `compile_frontend_core`（139 行目）の本体をこのヘルパ経由で実行する。
`#[cfg(not(target_arch = "wasm32"))]` 環境では、`std::thread::scope` と `std::thread::Builder::new().name("mimoid-compile".to_owned()).stack_size(DEFAULT_COMPILE_STACK_BYTES).spawn_scoped(scope, f)` を用いて、既定スタックサイズ `DEFAULT_COMPILE_STACK_BYTES = 64 * 1024 * 1024`（`64 MiB`、`ulimit -s 65520` の検証値と同等）のスレッド上でデコード、降下、最適化、およびコード生成を実行する。
ワーカースレッドがパニックした場合は、`std::panic::resume_unwind` で呼び出し元へ再送出する。
スレッド起動に失敗した場合（OS 資源不足等）は、呼び出し元のスレッドで `f()` をそのまま実行する。
`#[cfg(target_arch = "wasm32")]` 環境ではスレッド生成を行わず、呼び出し元で `f()` を直接実行する。

あわせて、実装時の記録として、`tett23/emet ADR 0118` の結合 4 パッケージを `8 MiB` スレッドで再現したバックトレースを PR 説明または検証ログに残し、実際に最もスタックを消費していたパスを特定できるようにする。

## 実装しないこと

- `Cargo.toml` および `crates/mimoid-ir/Cargo.toml` への外部クレート（`stacker` 等）の追加は行わない。
- `simplify_core`、`sink_single_thunk_inner`、`unforce_var`、`lower_val_expr`、`lower_tail_expr` 等の IR パス全体の明示スタック化リファクタリングは、差分規模と意味論退行リスクが大きいため本 ADR の範囲外とする。
- `crates/mimoid-native/src/elf.rs` および `crates/mimoid-native/src/coff.rs` はすでに動的サイズ計算を用いているため変更しない。
- `crates/mimoid-native/src/linker/macho_link.rs:779-780` の `build_chained_fixups` 複数ページ対応は、今回の `emit_macho_image` 障害と別経路のため本 ADR では変更しない。
- `emit_macho_image` の `codesig_off.div_ceil(4096)`（CodeDirectory ページサイズ）は変更しない。

## 型とデータ構造

`crates/mimoid-native/src/macho.rs` で変更する `build_chained_fixups` のシグネチャと `src/lib.rs` に追加するヘルパのシグネチャは次のとおりである。

```rust
// crates/mimoid-native/src/macho.rs
const GOT_SLOTS_PER_PAGE: usize = PAGE_SIZE / 8; // 2048
const DYLD_CHAINED_PTR_START_NONE: u16 = 0xFFFF;

fn build_chained_fixups(
    data_const_off: u64,
    data_const_seg_size: usize,
    imports: &[String],
    seg_count: usize,
    data_const_seg_idx: usize,
) -> Vec<u8>

// src/lib.rs
const DEFAULT_COMPILE_STACK_BYTES: usize = 64 * 1024 * 1024;

fn run_with_compile_stack<T, F>(f: F) -> T
where
    F: FnOnce() -> T + Send,
    T: Send,
```

## 不変条件

- I1: `emit_macho_exe` と `emit_macho_dylib` が生成する Mach-O イメージにおいて、`__DATA` セグメントの `vmsize` と `filesize` はともに `PAGE_SIZE`（`0x4000`）の正の整数倍かつ `obj.data_size.max(8)` 以上であり、`__data` セクションの終端（`addr + size` および `offset + size`）は `__DATA` セグメントの終端を越えない。
- I2: `emit_macho_exe` と `emit_macho_dylib` が生成する Mach-O イメージにおいて、`__DATA_CONST` セグメントの `vmsize` と `filesize` はともに `PAGE_SIZE`（`0x4000`）の正の整数倍かつ `imports.len() * 8` 以上であり、`__got` セクションの終端は `__DATA_CONST` セグメントの終端を越えない。
- I3: `emit_macho_image` の `LC_DYLD_CHAINED_FIXUPS` が指す `dyld_chained_starts_in_segment` は `page_count == data_const_seg_size / PAGE_SIZE` を記録し、インポートを持つ各ページの `page_start` は `0`、インポートを持たないページの `page_start` は `0xFFFF` であり、各ページ内の GOT バインドチェーンはページ末尾または全インポート末尾で `next == 0` により終端する。
- I4: `emit_macho_image` が生成する `__DATA_CONST`、`__DATA`、および `__LINKEDIT` のファイル区間は互いに重ならず、`__DATA_CONST` は `__TEXT` 直後、`__DATA` は `__DATA_CONST` 直後、`__LINKEDIT` は `__DATA` 直後に配置され、`LC_CODE_SIGNATURE` の `dataoff` と `datasize` がファイル末尾と一致する。
- I5: 非 `wasm32` ホスト環境で `compile_mcore_binary` および `compile_frontend_core` を呼ぶと、呼び出し元スレッドが既定 `8 MiB` スタックであっても、デコード、降下、最適化、およびコード生成が `DEFAULT_COMPILE_STACK_BYTES`（`64 MiB`）のワーカースレッド上で実行され、パニックは呼び出し元へ再送出される。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `obj.data_size = 0`、`imports = []`（既定 3 インポートへフォールバック） | `__DATA` と `__DATA_CONST` はともに `0x4000`、`page_count = 1`、`page_start[0] = 0`、セグメント重複なし | I1, I2, I3, I4 |
| `obj.data_size = 16_384`（`PAGE_SIZE` ちょうど） | `__DATA` の `vmsize` と `filesize` は `0x4000`、`__data` 終端は `__DATA` 終端と一致 | I1, I4 |
| `obj.data_size = 16_385`（`PAGE_SIZE + 1`） | `__DATA` の `vmsize` と `filesize` は `0x8000`、`__data` 終端は `__DATA` 終端以内 | I1, I4 |
| `obj.data_size = 21_032`（`peg-hs` 4 パッケージ結合の実測値） | `__DATA` の `vmsize` と `filesize` は `0x8000`（`32,768`）、`dyld` ロード成功 | I1, I4 |
| `imports.len() = 2_048`（`got_size = 0x4000` ちょうど） | `__DATA_CONST` は `0x4000`、`page_count = 1`、最後のエントリの `next = 0` | I2, I3, I4 |
| `imports.len() = 2_049`（`got_size = 0x4008`、`1` エントリ超過） | `__DATA_CONST` は `0x8000`、`page_count = 2`、`page_start = [0, 0]`、`idx = 2047` と `idx = 2048` の双方で `next = 0` | I2, I3, I4 |
| 既定 `8 MiB` スレッドから深いネストの `FrontendCoreModule` または `MCOR` バイナリを `compile_mcore_binary` と `compile_frontend_core` へ渡す | スタックオーバーフローせずコンパイルが完了し、外部依存は増えない | I5 |

## 受けいれ条件

- A1: `cargo test --locked --all-targets`（新規 `adr0155` テストを含む）が通過する。
- A2: `crates/mimoid-native` の Mach-O テストで、`obj.data_size = 0`、`16_384`、`16_385`、`21_032`、および `imports.len() = 2_048`、`2_049` に対して `I1` から `I4` を検証する。
- A3: `aarch64-apple-darwin` 環境で `obj.data_size = 21_032` を持つ生成 Mach-O 実行形式が `dyld` エラーなく実行できる。
- A4: `compile_mcore_binary` および `compile_frontend_core` を既定 `8 MiB` スレッドから呼び出し、`ulimit -s` を変更せずに深い式ネストおよび `tett23/emet ADR 0118` の結合 4 パッケージ相当をコンパイルできる。
- A5: `Cargo.toml` と `crates/mimoid-ir/Cargo.toml` に外部クレート依存が追加されていない。

## テスト設計

- `crates/mimoid-native/src/macho.rs` の単体テストまたは `crates/mimoid-native/tests/adr0155.rs` に次を追加する。
  - `adr0155_i1_i4_macho_data_segment_dynamic_alignment`: `obj.data_size` が `0`、`16_384`、`16_385`、`21_032` の各ケースで、`emit_macho_exe` と `emit_macho_dylib` の `__DATA` / `__DATA_CONST` / `__LINKEDIT` ヘッダ、セクション終端、非重複、`LC_CODE_SIGNATURE` 末尾一致を検証する。
  - `adr0155_i2_i3_i4_macho_got_multipage_chained_fixups`: `imports.len()` が `2_048` および `2_049` のケースで、`__DATA_CONST` サイズ、`page_count`、`page_start` 配列、およびページ境界 `idx = 2047` と末尾の `next = 0` を検証する。
  - `adr0155_a3_large_data_macho_executes_on_macos`（`#[cfg(all(target_os = "macos", target_arch = "aarch64"))]`）: `obj.data_size = 21_032` を持つ最小 Mach-O 実行形式を書き出し、実行して終了コード `0` を確認する。
- `tests/adr0155.rs` に次を追加する。
  - `adr0155_i5_a4_compile_on_default_stack`: 明示的に `8 * 1024 * 1024` バイトのスレッド上から、深い式ネスト（`Let` 等の連鎖で既定スタックを圧迫する入力）を含む `MCOR` バイナリおよび `FrontendCoreModule` を `compile_mcore_binary` と `compile_frontend_core` へ渡し、スタックオーバーフローせず完了することを検証する。
  - `adr0155_i5_compile_stack_panic_propagates`: `run_with_compile_stack` 内で発生したパニックが呼び出し元へ再送出されることを、`std::panic::catch_unwind` で検証する（非 `wasm32` ホストではスレッド名が `mimoid-compile` であることも確認する）。

## トレードオフ

スタックオーバーフロー対策として `stacker` クレートを導入する案は、`mimoid` の外部依存ゼロ方針（`Cargo.toml`、`crates/mimoid-ir/Cargo.toml`）に反するため採らない。
全再帰パスを明示スタックへ書き直す案は、`simplify.rs`、`thunk.rs`、`lower.rs` にまたがる大規模変更となり、最適化や例外解析の意味論退行リスクが高いため見送る。
`std::thread::Builder::stack_size(64 * 1024 * 1024)` と `std::thread::scope` でライブラリ境界にスタックを確保する案は、外部依存ゼロで既存 CLI（`languages/common/src/cli.rs:483-498`）と同じ方針であり、`emet` などすべてのライブラリ利用側を最小差分で救える。
一方で、呼び出しごとにスレッド生成のわずかなオーバーヘッドが生じることと、`64 MiB` をさらに超える極端な入力では再びスタック不足になりうる点がトレードオフであり、後者が発生した時点で実測フレームに基づく明示スタック化を別 ADR で検討する。

Mach-O の `build_chained_fixups` については、`__DATA_CONST` のサイズだけを動的化して `page_count = 1` のままにすると `imports.len() > 2,048` で壊れたバイナリを生む。
あわせて複数ページ対応することで変更行数は十数行増えるが、`page_count == 1` の既存出力とバイト同一性を保ちつつ不変条件 `I2` と `I3` を閉じられる。

## 参考文献

- `tett23/mimoid` `984a8d4ea05daf28fe8030482c9717351fd33402`: `Cargo.toml:1-31`、`crates/mimoid-ir/Cargo.toml:1-8`、`src/lib.rs:123-160`、`crates/mimoid-native/src/macho.rs:24,326-392,414-421,453-501,593-668,775-779,822-829,932-988,997`、`crates/mimoid-native/src/linker/macho_link.rs:205-253,735-788`、`crates/mimoid-native/src/elf.rs:54-56,115-126,255-259,338-348`、`crates/mimoid-native/src/coff.rs:281-293`、`crates/mimoid-ir/src/mcore/mod.rs:46-165`、`crates/mimoid-ir/src/mcore/simplify.rs:1080,1710,1895-1901`、`crates/mimoid-ir/src/mcore/thunk.rs:15-57,740-798`、`crates/mimoid-ir/src/mssa/lower.rs:1906,2792`、`languages/common/src/cli.rs:483-498`
- `tett23/emet ADR 0118`（`peg-hs` コアパッケージの E2E 統合、`eeca5b7bbc5c82ed0328b46f33b805802e097bfc` / `peg-hs` `758ba17ac10421e1ed44ac19466b00e566a635e8`）
- Apple Mach-O `dyld` chained fixups (`<mach-o/fixup-chains.h>`: `dyld_chained_starts_in_segment`, `DYLD_CHAINED_PTR_64_OFFSET`, `DYLD_CHAINED_PTR_START_NONE`)
