# ADR 0099: ネイティブのライブラリ出力（.o と .a）から calloc と free の libc 依存を除く

Status: superseded [{"part":"macOS と Linux のライブラリの割り当てのうち、256 バイトを超え 64 KiB 以下の塊を、1 個ごとに `mmap` すること","by":["docs/adr/0222-allocate-large-blocks-from-spans.md"],"kind":"replace"}]

## 文脈

`mimoid` が Linux 向けに生成する実行ファイル（`EmitKind::Exe` と `EmitKind::Auto`）および共有ライブラリ（`EmitKind::SharedLib`）は、すでに `libc` を使わず、`__NR_mmap` 直接システムコールと自己完結したバンプアロケータで動作している。
しかし、同じ Linux 向けの再配置可能オブジェクト（`EmitKind::Obj`、`.o`）と静的ライブラリ（`EmitKind::StaticLib`、`.a`）は、外部インポートの一覧（`extern_imports`）に `calloc` と `free` を依然として出力する。

この外部シンボル参照により、下流の静的リンク環境では `libc` への依存が残る。
たとえば Emet は、[Emet ADR 0071](https://github.com/tett23/emet/blob/main/docs/adr/0071-embed-the-parser-compiled-by-mimoid.md) において `mimoid` がコンパイルしたパーサーを静的ライブラリ（`.a`）として Rust バイナリへ結合する方針を採っており、同時に Linux で `libc` 非依存の静的バイナリを目指している。
`mimoid` の `Obj` や `StaticLib` が `calloc` と `free` を要求する限り、`x86_64-unknown-linux-musl` や `aarch64-unknown-linux-gnu` の静的結合で `libc` のアロケータを引き込むか、`--defsym` による空定義の回避策が必要になる。

そこで本 ADR は、Linux ターゲットの `Obj` と `StaticLib` 出力から `calloc` と `free` の `libc` 依存を取り除き、`__NR_mmap` と `__NR_munmap` および内部フリーリストによる自己完結アロケータへ移行する設計と不変条件を定める。

## 調査した事項

`mimoid` リポジトリのコミット `b24d1b506c01bd6190a5bfcf23235df1982e4f54` を調査し、以下の一次事実を確認した。

- `src/lib.rs`（111–145 行）の `EmitKind` は `Auto`、`Exe`、`Obj`、`StaticLib`、`SharedLib` の 5 つを持ち、`EmitKind::is_library()` は `StaticLib` と `SharedLib` のときに `true` を返す。
- `src/native/mod.rs` の `emit_native_with_options_profiled`（1084–1169 行）は 1092 行で `let as_exe = matches!(emit, EmitKind::Auto | EmitKind::Exe);` と定義している。`Aarch64AppleDarwin`（1099 行）には `as_exe` をそのまま渡す一方、`Aarch64UnknownLinuxGnu`（1118 行）と `X86_64UnknownLinuxGnu` と `X86_64UnknownLinuxMusl`（1149 行）には `as_exe || emit == EmitKind::SharedLib` を渡しており、Linux では `Obj` と `StaticLib` だけが `as_exe == false` 経路に入る。
- `src/native/aarch64.rs` の `emit_aarch64_program_with_options`（532–712 行、分岐は 655–687 行）は、`emit_entry`（実行ファイルの入口シンボル `_start` または `_main` を生成するかを表す内部フラグ）が偽かつ `!as_exe` のときに `calloc` と `free`（Darwin では `_calloc` と `_free`）を `extern_imports` へ追加する。`src/native/x86_64.rs` の `emit_x86_64_program_with_options`（545–698 行、分岐は 653–673 行）は未使用引数 `_os` を持ち（`TargetTriple` に x86_64 Darwin ターゲットは存在しない）、`!emit_entry && !as_exe` のときに無条件で `calloc` と `free` を追加する。対照的に `as_exe == true` の Linux 出力（`Exe`、`Auto`、`SharedLib`）は何もインポートせず、Darwin の `as_exe == true` 出力だけが `_mmap`（および `emit_entry` 時の `_exit` と `_write`）をインポートする。
- `src/native/aarch64.rs`（775–928 行）と `src/native/x86_64.rs`（742–885 行）の `__mimoid_alloc` は、`!as_exe` のとき `calloc` を呼び、`is_library` 時（`StaticLib`）にのみ 16 バイトの前置ヘッダ `[size, NATIVE_ALLOC_COOKIE]` を置いて `DATA_OFF_HEAP_USED`（使用中ヒープバイト数を保持する `.data` オフセット `48`、`__mimoid_heap_in_use` が返す値）を加算する。`!is_library` 時（`Obj`）は 16 バイトヘッダを置かず、`metering_active` が有効なときだけ `DATA_OFF_HEAP_USED` を加算する（`aarch64.rs` の 802–804 と 838–851 行、`x86_64.rs` の 772–774 と 804–816 行）。`as_exe == true` のときは `.data` 内の `[heap_base, heap_cur, heap_end]`（オフセット `0`、`8`、`16`）を使うバンプ確保と、低速経路での `max(size, 16 MiB)` の `__NR_mmap`（AArch64 は `x8 = 222`、x86_64 は `rax = 9`、`MAP_PRIVATE | MAP_ANONYMOUS = 0x22`）を行う。
- `src/native/aarch64.rs`（1024–1149 行）と `src/native/x86_64.rs`（985–1108 行）の `__mimoid_drop` は、`!as_exe` のとき `TAG_CLOSURE`、`TAG_TRAMP_MORE`、`TAG_MUTARRAY`、`ptr_mask` に従って子要素を再帰解放し、`is_library` 時のみ 16 バイトヘッダから `DATA_OFF_HEAP_USED` を減算した上で `free`（Darwin では `_free`）へ分岐する。`as_exe == true` のときは参照カウントを 0 にした後に解放を行わない。
- `src/native/aarch64.rs`（1779–1786 行）と `src/native/x86_64.rs`（1761–1768 行）の `__mimoid_reset_heap` は、`DATA_OFF_HEAP_CUR`（現在アリーナの次の空き位置を指すオフセット `8`）を `DATA_OFF_HEAP_BASE`（オフセット `0`）へ戻し、`DATA_OFF_HEAP_USED` と `DATA_OFF_ERR`（ランタイムエラー種別を保持するオフセット `64`）を `0` にするが、オフセット `16` の `heap_end` を更新しないため、複数アリーナを `mmap` した後にリセットすると `heap_end` が別アリーナ末尾を指したまま残る。
- `src/native/aarch64.rs`（930–978 行、分岐は 954–969 行）と `src/native/x86_64.rs`（888–939 行、分岐は 914–930 行）の `__mimoid_is_string` は、`as_exe == true` で `[heap_base, heap_cur]` の範囲検査を使い、`!as_exe` で `addr >= 0x10000` の下限検査を使う。
- `src/native/mod.rs`（752–767 行）は `.data` 領域の大きさを `NATIVE_DATA_SIZE = 128` バイトと定め、`0..119` バイトを `DATA_OFF_HEAP_BASE` から `DATA_OFF_EXC_VAL` までに割り当て、`120..127` バイトを未使用としている。
- `src/wasm_embed.rs`（238–310 行）は `FREELIST_BIN_SIZES: [i32; 8] = [16, 24, 32, 48, 64, 96, 128, 256]` を定義し、`src/wasm.rs`（1288–1290、1478–1900 行）は同じ 8 段階サイズクラスのフリーリストを用いて `__mimoid_drop` による回収と `__mimoid_alloc` による再利用を実現している。
- `tests/cyclic_and_perceus_adr0009.rs`（691–701 行）は Linux 向け `x86_obj` の `extern_imports` に `"free"` が含まれ、かつ `relocs` に `RelocTarget::Func(n) if n == "free"` が含まれることを検証している。また `tests/mold_link_boundary_adr0010.rs`（264、266、325–340、366、368、535–537、586–588、631–633 行）は `--defsym=calloc=0` と `--defsym=free=0` を渡して Linux 向け `.o` を `mimoid-link`（`mimoid` 同梱の `mold` ベースリンカ）でリンクし、指定が無いと未定義シンボルで失敗することを検証している。

## 実装すること

### 1. Linux の Obj と StaticLib からの外部インポート除去

Linux ターゲット（`x86_64-unknown-linux-gnu`、`x86_64-unknown-linux-musl`、`aarch64-unknown-linux-gnu`）では、`EmitKind::Obj` と `EmitKind::StaticLib` を含む全出力で `calloc` と `free` を `extern_imports` に出力しない。
`src/native/aarch64.rs`（683–687 行）と `src/native/x86_64.rs`（667–670 行）の `!as_exe` 分岐について、`NativeOsKind::LinuxGnu` と `NativeOsKind::LinuxMusl` ではインポート発行を省き、`NativeOsKind::Darwin` の `!as_exe` だけに従来の `_calloc` と `_free` インポートを残す。

### 2. __NR_mmap と __NR_munmap およびフリーリストによる自己完結アロケータ

Linux の `!as_exe` 出力（`Obj` と `StaticLib`）の `__mimoid_alloc` は、`calloc` 呼び出しを廃し、共通の 16 バイト前置ヘッダ形式と 8 段階サイズクラスの内部フリーリストおよび `__NR_mmap` を組み合わせた自己完結アロケータへ統一する。
`Obj`（`!is_library`）にも `StaticLib`（`is_library`）と同じ 16 バイト前置ヘッダと `DATA_OFF_HEAP_USED` 更新を適用し、`__mimoid_drop` がすべての Linux `!as_exe` 出力で一律にブロック種別とサイズを判別して回収できるようにする。

`__mimoid_alloc` のサイズ決定と確保手順は次の順序で行う。

1. 要求サイズ `size` を 8 バイト境界へ切り上げ、最小値を `16` バイトとする（`aligned = max((size + 7) & !7, 16)`、すなわち `0` バイト要求でもフリーリスト連結ポインタ用に 16 バイトを割り当てる）。
2. `aligned <= 256` のときは `FREELIST_BIN_SIZES = [16, 24, 32, 48, 64, 96, 128, 256]` の最小適合ビンサイズ `block_size` を選び、これが `DATA_OFF_HEAP_USED` の計上単位となる。`aligned > 256` のときは `mapped_bytes = (16 + aligned + 4095) & !4095` を計算し、これが `DATA_OFF_HEAP_USED` の計上単位となる。
3. `metering_active` が有効な場合は、計上単位（`block_size` または `mapped_bytes`）を加算した値が `DATA_OFF_HEAP_LIMIT`（オフセット `56`）を超えないかを検査する。
4. `aligned <= 256` の場合は、まず該当ビンのフリーリスト先頭からポップしてペイロード `block_size` バイトをゼロ埋めし、空であれば現在アリーナの `heap_cur` から `16 + block_size` バイトをバンプ確保する。現在アリーナに空きが無ければ `__NR_mmap`（`MAP_PRIVATE | MAP_ANONYMOUS = 0x22`）で 16 MiB アリーナを新規確保し、先頭 16 バイトをアリーナ連結リストへ繋いだうえで残余から切り出す。
5. `aligned > 256` の場合は、直接 `__NR_mmap` で `mapped_bytes` バイトを確保し、16 バイト前置ヘッダに `[mapped_bytes, NATIVE_ALLOC_COOKIE_MMAP]` を書き込む。
6. いずれの経路でも `__NR_mmap` が Linux カーネルのエラー範囲（符号付き `-4095..=-1`、すなわち符号なし `>= 0xFFFF_FFFF_FFFF_F001`）を返した場合は、`DATA_OFF_ERR` に `NATIVE_ERR_HEAP_LIMIT`（`4`）を記録したうえで、`TrapMode::WasmTrap` 時はトラップ命令（`brk` または `ud2`）を発行し、それ以外は `DATA_OFF_HEAP_USED` を増やさず `0`（NULL）を返す。

`calloc` と等価なゼロ初期化を保つため、フリーリストからポップしたブロックは返却前にペイロードをゼロ埋めし、`__NR_mmap` から新たに得た領域はカーネルのゼロ初期化をそのまま使う。

Linux の `!as_exe` 出力の `__mimoid_drop` は、参照カウントが 0 に達したとき現行どおり子要素（`TAG_CLOSURE`、`TAG_TRAMP_MORE`、`TAG_MUTARRAY`、`ptr_mask`）を再帰的に解放した後、`free` へ分岐する代わりに内部回収を行う。
`[ptr - 8]` の識別子が `NATIVE_ALLOC_COOKIE` であれば `[ptr - 16]` の `block_size`（16 以上 256 以下）を `DATA_OFF_HEAP_USED` から減算したうえで対応ビンのフリーリスト先頭へ戻し、`NATIVE_ALLOC_COOKIE_MMAP` であれば `[ptr - 16]` の `mapped_bytes` を `DATA_OFF_HEAP_USED` から減算したうえで `__NR_munmap(ptr - 16, mapped_bytes)`（x86_64 はシステムコール番号 `11`、AArch64 は `215`）でカーネルへ返却する。

### 3. ヒープ計測の整合とアリーナリセットおよび既存テストの更新

[ADR 0050](0050-call-haskell-functions-from-a-host-with-byte-strings.md) のヒープ使用量契約（不変条件 `I3`）を `libc` なしで維持するため、`__mimoid_alloc` と `__mimoid_drop` の双方で同じ計上単位（小中ブロックは `block_size`、大ブロックは `mapped_bytes`）を使って `DATA_OFF_HEAP_USED` を増減する。
`__mimoid_drop` の減算時は、値が 0 未満にならず 0 に飽和するガードを置き、他ブロックの使用量を誤って削らないようにする。

`__mimoid_reset_heap` は、複数アリーナにまたがる `heap_end` 不整合を防ぐため、`DATA_OFF_ARENA_HEAD`（オフセット `120`）に繋いだ全 16 MiB アリーナを走査して `__NR_munmap` で解放する。
あわせて `DATA_OFF_HEAP_BASE`、`DATA_OFF_HEAP_CUR`、`DATA_OFF_HEAP_END`（オフセット `16`）、`DATA_OFF_ARENA_HEAD`、`DATA_OFF_HEAP_USED`、`DATA_OFF_ERR`、および 8 ビンのフリーリスト先頭ポインタ（`DATA_OFF_FREELIST_BINS`）をすべて `0` に戻す。

Linux の `!as_exe` における `__mimoid_is_string` は、複数回の `__NR_mmap` と `__NR_munmap` によりヒープ領域が非連続になるため、現行の `addr >= 0x10000` による下限検査をそのまま維持する。

既存の統合テストが前提としていた Linux `Obj` の `calloc` と `free` 依存は本 ADR に合わせて更新する。
`tests/cyclic_and_perceus_adr0009.rs`（691–701 行）では Linux `Obj` の `extern_imports` と `relocs` に `calloc` と `free` が含まれないことを検証するよう改める。
また `tests/mold_link_boundary_adr0010.rs`（264、266、325–340、366、368、535–537、586–588、631–633 行）では `--defsym=calloc=0` と `--defsym=free=0` を外してリンク成功を確認し、未定義シンボル失敗ケース（`adr0010_i3`）は別の意図的な未定義外部シンボルで検証する。

## 実装しないこと

- macOS（`aarch64-apple-darwin`）における `/usr/lib/libSystem` 境界（`Exe` の `_exit`、`_mmap`、`_write`、および `!as_exe` の `_calloc`、`_free`）の除去は行わない。Apple は macOS で生システムコール番号の ABI 安定性を保証しておらず、この境界保持は Go ランタイムの設計方針とも一致する。
- WebAssembly ターゲット（`wasm32-unknown-unknown`、`wasm32-wasip1`、`wasm32-wasip2`）の線形メモリアロケータおよびフリーリスト実装は変更しない。
- Linux の `Obj` と `StaticLib` におけるアリーナとフリーリストのマルチスレッド排他制御は本 ADR に含めず、[ADR 0095](0095-multithreaded-concurrent-runtime.md) の並行ランタイム設計に委ねる。
- `EmitKind::Exe`、`EmitKind::Auto`、および `EmitKind::SharedLib`（Linux では既存の `as_exe || emit == EmitKind::SharedLib` 経路により `calloc` と `free` をすでにインポートしていない）の `__mimoid_drop` に対する回収追加は行わない。

## 型とデータ構造

`src/native/mod.rs` の `.data` セグメント定義（`NATIVE_DATA_SIZE`）と 16 バイト前置ブロックヘッダを以下のとおり拡張する。
既存の `DATA_OFF_HEAP_BASE`（0）から `DATA_OFF_EXC_VAL`（112）までのオフセットは維持し、未使用であったオフセット `16` に `DATA_OFF_HEAP_END` を、オフセット `120` に `DATA_OFF_ARENA_HEAD` を明示的に割り当てる。

```rust
// src/native/mod.rs
pub(crate) const DATA_OFF_HEAP_END: usize = 16;
pub(crate) const DATA_OFF_ARENA_HEAD: usize = 120; // intrusive singly-linked list of 16 MiB bump arenas
pub(crate) const DATA_OFF_FREELIST_BINS: usize = 128; // u64 x 8 bins: [16, 24, 32, 48, 64, 96, 128, 256]
pub(crate) const NATIVE_DATA_SIZE: usize = 192;

pub(crate) const NATIVE_ALLOC_COOKIE: u64 = 0x4D49_4D4F_4259_5445; // "MIMOBYTE" (freelist-managed aligned <= 256B)
pub(crate) const NATIVE_ALLOC_COOKIE_MMAP: u64 = 0x4D49_4D4F_4D4D_4150; // "MIMOMMAP" (dedicated mmap aligned > 256B)
```

16 MiB アリーナ先頭と各ブロックのメモリ配置は次のとおりとする。

```text
16 MiB バンプアリーナ先頭 16 バイト（__NR_mmap の戻り値 arena_ptr）:
  [arena_ptr + 0]: prev_arena_ptr (u64, 次ノードが無ければ 0)
  [arena_ptr + 8]: arena_bytes (u64, 16 * 1024 * 1024)
  [arena_ptr + 16..]: バンプ確保領域（最初の heap_cur は arena_ptr + 16）

フリーリスト対象ブロック（8 バイト整列後サイズ aligned <= 256 B、8 ビン切上げ: 16, 24, 32, 48, 64, 96, 128, 256）:
  [ptr - 16]: block_size (u64, 16..=256)
  [ptr - 8]:  NATIVE_ALLOC_COOKIE (u64)
  [ptr + 0..]: ユーザーペイロード（解放済み時は [ptr + 0] に次ブロック ptr を格納）

大ブロック（8 バイト整列後サイズ aligned > 256 B）:
  [ptr - 16]: mapped_bytes (u64, 16 + aligned を 4096 バイト境界へ切り上げた値)
  [ptr - 8]:  NATIVE_ALLOC_COOKIE_MMAP (u64)
  [ptr + 0..]: ユーザーペイロード
```

## 不変条件

- `I1`: Linux ターゲット（`x86_64-unknown-linux-gnu`、`x86_64-unknown-linux-musl`、`aarch64-unknown-linux-gnu`）の `EmitKind::Obj` と `EmitKind::StaticLib` 出力は、`extern_imports` および `nm -u` の未定義シンボル一覧に `calloc` と `free` を含まない。
- `I2`: Linux ターゲットの `EmitKind::Obj` と `EmitKind::StaticLib` 出力において、`__mimoid_alloc` は 0 バイトおよび 1 MiB を含む任意の要求サイズに対して 8 バイト整列かつゼロ初期化された領域を返し、`__mimoid_drop` は `free` を呼ばずに内部フリーリスト返却または `__NR_munmap` で解放する。
- `I3`: Linux ターゲットの `EmitKind::Obj` と `EmitKind::StaticLib` 出力において、ヒープ値を返す関数を 10,000 回連続して呼び出し、毎回返却値を `__mimoid_drop` で解放したとき、最初の呼び出し後と 10,000 回目の呼び出し後の `__mimoid_heap_in_use` の増加は 4 KiB 未満にとどまる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| Linux 3 ターゲットでの `EmitKind::Obj` と `EmitKind::StaticLib` 出力 | `extern_imports` と `nm -u` に `calloc` および `free` が存在しない | I1 |
| `aarch64-apple-darwin` での `EmitKind::Obj` と `EmitKind::StaticLib` 出力 | 従来どおり `_calloc` と `_free` を保持し、`libSystem` 境界が変わらない | I1 |
| `__mimoid_alloc(0)` による 0 バイト確保と `__mimoid_drop` | 最小ビン（16 バイト）のゼロ初期化領域を返し、解放後も破綻しない | I2 |
| 256 バイト（最大フリーリストビン境界）の確保と解放の繰り返し | 解放後に同じアドレスがゼロ初期化状態で再利用される | I2, I3 |
| 264 バイトおよび 1 MiB（フリーリスト上限超え）の確保と解放 | 直接 `__NR_mmap` で確保し、`__mimoid_drop` 時に `__NR_munmap` で返却して `__mimoid_heap_in_use` が元に戻る | I2, I3 |
| 16 MiB 超のアリーナ消費後に `__mimoid_reset_heap` を呼び、再度 `__mimoid_alloc` を呼ぶ | 複数アリーナが `__NR_munmap` で回収され、新アリーナから破綻なく確保できる | I2, I3 |
| バイト列返却関数を 10,000 回呼び出し、毎回 `__mimoid_drop` で解放 | 1 回目後と 10,000 回目後の `__mimoid_heap_in_use` 増加が 4 KiB 未満 | I3 |

## 受けいれ条件

- `A1`: `x86_64-unknown-linux-gnu`、`x86_64-unknown-linux-musl`、`aarch64-unknown-linux-gnu` 向けの `EmitKind::Obj` と `EmitKind::StaticLib` 出力を `nm -u`（または ELF シンボル検査）で確認したとき、`calloc` と `free` の未定義参照がゼロであり、`mimoid-link` による `--defsym` なしでの静的リンクが成功する。
- `A2`: Linux ターゲット向けの `EmitKind::Obj` と `EmitKind::StaticLib` 出力をホスト側バイナリとリンクして Linux ホスト上で実行したとき、0 バイトと 1 MiB の往復、および 10,000 回連続呼び出し後の `__mimoid_heap_in_use` 境界（[ADR 0050](0050-call-haskell-functions-from-a-host-with-byte-strings.md) の `I3`）がすべて成立する。

## テスト設計

最初に境界の表の各行に対応する結合テストを書き、未実装の状態で失敗することを確かめてから実装へ進む。
各テストの名前には不変条件と受けいれ条件の番号を接頭辞として付ける。

- `adr0099_i1_linux_obj_and_staticlib_omit_calloc_and_free_imports`: macOS と Linux の両ホスト上で実行でき、Linux 3 ターゲットの `Obj` と `StaticLib` 出力で `extern_imports` と生成 ELF および `.a` のシンボル表に `calloc` と `free` が存在しないこと、および `aarch64-apple-darwin` の `Obj` と `StaticLib` が `_calloc` と `_free` を維持することを検証する。あわせて `mimoid-link --target x86_64-unknown-linux-musl`（`-e <入口シンボル>` 指定）と `aarch64-unknown-linux-gnu` での `--defsym` なしリンク成功を確かめる。
- `adr0099_i2_linux_self_contained_alloc_and_drop_boundaries`: `#[cfg(target_os = "linux")]` でゲートした実行テストとして、`__mimoid_alloc` に `0`、256、264、1 MiB を渡した後に `__mimoid_drop` を呼び、ゼロ初期化、256 バイト以下のフリーリスト再利用、264 バイト以上の `__NR_munmap` 解放、複数アリーナ後の `__mimoid_reset_heap` 復帰、および `__mimoid_heap_in_use` 増減を検証する（非 Linux ホストでは Linux `Obj` の機械語に `__NR_mmap` と `__NR_munmap` 発行と外部 `calloc`/`free` リロケーション不在が含まれることを検査する）。
- `adr0099_i3_linux_staticlib_ten_thousand_calls_heap_bounded`: [ADR 0050](0050-call-haskell-functions-from-a-host-with-byte-strings.md) の `echoBytes` 相当関数を Linux 向け `StaticLib` として生成し、`#[cfg(target_os = "linux")]` 上で 10,000 回呼び出しと毎回 `__mimoid_drop` を行い、1 回目後と 10,000 回目後の `__mimoid_heap_in_use` 増加が 4 KiB 未満であることを検証する。
- `adr0099_a1_a2_no_libc_static_link_and_roundtrip`: ホスト側 C または Rust ハーネスを `libc` の `calloc` と `free` に頼らずリンクし、`nm -u` 検査と `mimoid-link -e` による静的リンク（`A1`、全ホスト）と Linux 上での 0 バイトおよび 1 MiB および 10,000 回実行（`A2`、`#[cfg(target_os = "linux")]`）を一貫して検証する。

## トレードオフ

`libc` の `calloc` と `free` へ委ねる従来方式と比べ、8 ビンフリーリストと `__NR_mmap` と `__NR_munmap` の制御を `x86_64` と `aarch64` のコード生成器へ直接出力するため、ランタイムヘルパの機械語サイズとアセンブラ保守コストがわずかに増える。
また、256 バイトを超えるブロックごとに `__NR_mmap` と `__NR_munmap` を発行するため、大ブロックを短周期で確保と破棄を繰り返すワークロードではシステムコール費用が増える余地がある。

しかし、この選択により Linux 向けの `Obj` と `StaticLib` から `libc` のアロケータ依存を完全に排除でき、Emet のような `libc` 非依存の静的バイナリが追加の C ランタイムや `--defsym` 回避策なしで `mimoid` 製ライブラリを組み込める。
さらに、256 バイト以下の小オブジェクトは 8 ビンフリーリストによりシステムコールを発行せずユーザー空間で即座に再利用でき、実行ファイル出力とライブラリ出力で Linux カーネル境界の設計が統一される。

## 参考文献

- [ADR 0010](0010-mold-native-link-boundary.md)
- [ADR 0018](0018-host-effects-metering-and-embed-abi.md)
- [ADR 0050](0050-call-haskell-functions-from-a-host-with-byte-strings.md)
- [ADR 0095](0095-multithreaded-concurrent-runtime.md)
- [Emet ADR 0071](https://github.com/tett23/emet/blob/main/docs/adr/0071-embed-the-parser-compiled-by-mimoid.md)
- Emet リポジトリ `docs/research/2026-12-17-libc-openssl-independence-and-go-runtime.md`（参照日: 2026-12-17）
- `mimoid` リポジトリ（コミット `b24d1b506c01bd6190a5bfcf23235df1982e4f54`）、`src/lib.rs`、`src/native/mod.rs`、`src/native/aarch64.rs`、`src/native/x86_64.rs`、`src/wasm.rs`、`src/wasm_embed.rs`、`tests/cyclic_and_perceus_adr0009.rs`、`tests/mold_link_boundary_adr0010.rs`
