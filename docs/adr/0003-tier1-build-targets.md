# ADR 0003: 第 1 級ターゲット 7 環境向けコード生成の順次実装

Status: accepted

## 文脈

[ADR 0002](0002-emet-wasm-poc.md) により、Emet の AST から `mCore` と `mSSA` を経て `wasm32-unknown-unknown` 向けのコア WebAssembly モジュールを生成するパイプラインが動作するようになった。
しかし、[README](../../README.md) と [仕様案](../../docs/research/backend-specification-draft.md) で定めた第 1 級ターゲット 7 環境のうち、残る 6 ターゲット（`wasm32-wasip1`、`wasm32-wasip2`、`aarch64-apple-darwin`、`aarch64-unknown-linux-gnu`、`x86_64-unknown-linux-gnu`、`x86_64-unknown-linux-musl`）のコード生成はまだ実装されていない。
本 ADR は、`Cargo.toml` の外部クレート依存なし方針を維持したまま、残る 6 ターゲットのコード生成を順次追加する設計と検証境界を定める。

## 調査した事項

本環境および現在の実装を調べ、以下の一次事実を確認した。

- `.github/workflows/ci.yml` の 125–137 行では、`x86_64-unknown-linux-gnu`、`x86_64-unknown-linux-musl`、`aarch64-unknown-linux-gnu`、`aarch64-apple-darwin`、`wasm32-unknown-unknown`、`wasm32-wasip1`、`wasm32-wasip2` の 7 ターゲットすべてで `--locked` の `cargo check` を要求している。
- `wasmtime 50.0.1` が本環境に存在し、`-W tail-call=y` および `-S preview2=y` のサポートを備えている。
- Apple LLVM 21.0.0 の `/usr/bin/objdump` は登録ターゲットに `aarch64`、`arm64`、`wasm32`、`x86-64` を含み、Mach-O（`mach-o arm64`）および ELF64（`elf64-littleaarch64`、`elf64-x86-64`）の再配置可能オブジェクトの逆アセンブルと再配置検査を受理した。また、`/usr/bin/clang` と `/usr/bin/ld` がホストの `aarch64-apple-darwin` 上で利用できる。
- `src/mssa.rs` の中間表現 `SsaProgram` は、値表現として 64 ビット符号付き整数とタグ付きヒープ参照を扱い、`Select`、`AllocCon`、`Dup`、`Drop`、`DropReuse`、`AllocReuse`、`TailCall`、`MakeClosure`、`ApplyClosure`、`Builtin` の各命令を持つ。

## 実装すること

### 1. 共通ターゲット指定 (`TargetTriple`) と出力形式 (`EmitKind`)

`src/lib.rs` に第 1 級ターゲット 7 環境を表す `TargetTriple` 列挙型と、出力形式を表す `EmitKind`（`Auto`、`Exe`、`Obj`）を追加し、`CompileOptions` に `target: TargetTriple` と `emit: EmitKind` を持たせる。
`TargetTriple` の既定値は後方互換のため `wasm32-unknown-unknown` とし、`EmitKind::Auto` のときはネイティブ 4 ターゲットに対して外部リンカ（`ld` / `cc`）および `codesign` を一切呼ばずに直接実行可能バイナリ（Linux は静的 ELF64 `ET_EXEC`、macOS はアドホック署名付き Mach-O `MH_EXECUTE`）を純粋 Rust だけで生成する。
また、`--emit obj` 指定時にはリンク用再配置可能オブジェクト（`.o`、`ET_REL` / `MH_OBJECT`）を出力する。
`CompileOutput` は生成されたターゲット識別子 `target` と生成バイト列 `artifact`（Wasm 系ターゲットでは既存互換の `wasm` にも同一バイト列を保持）を返す。
`src/main.rs` の CLI と `scripts/build-compiler.sh` が生成する `emetc` は `--target <triple>` および `--emit <auto|exe|obj>` を受け取り、どのホスト（および `mimoid.wasm`）からでも追加ツールチェーンなしで全ターゲットのバイナリを生成できる。

### 2. WebAssembly ターゲットの拡充 (`wasm32-wasip1` / `wasm32-wasip2`)

- **`wasm32-wasip1` (`src/wasm.rs`)**: `wasi_snapshot_preview1` の `fd_write` と `proc_exit` をインポートし、エントリ関数 `_start`、`"memory"`、および各公開関数をエクスポートするコア Wasm モジュールを生成する。`_start` は `main()` 関数が存在する場合に結果を文字列または 10 進整数として標準出力へ書き出し、`proc_exit(0)` で終了する。
- **`wasm32-wasip2` (`src/component.rs`)**: WebAssembly Component Model バイナリヘッダ（`\0asm\x0d\x00\x01\x00`）を持つ純粋 Rust コンポーネントエンコーダを実装する。内部に `wasm32-wasip1` 相当またはアダプタ付きのコア Wasm モジュール（セクション `0x01`）を埋め込み、Core Instance、Alias、Canonical ABI（`canon lift` / `canon lower`）、および `wasi:cli/run@0.2.0`（`run: func() -> result`）と標準出力出力境界（`wasi:cli/stdout@0.2.0`・`wasi:io/streams@0.2.0`）を接続した有効な Component バイナリを出力する。

### 3. ネイティブ AArch64 バックエンド (`aarch64-apple-darwin` / `aarch64-unknown-linux-gnu`)

`src/native/aarch64.rs` において、`SsaProgram` を入力として ARM64 機械語命令列を純粋 Rust で直接エンコードする。
関数呼び出しは AAPCS64 / Darwin ARM64 規約（引数 `x0`–`x7`、戻り値 `x0`、フレーム `x29`/`x30` とスピル用スタックフレーム）に従い、`SsaInst::Select` は `cmp` と `csel` による分岐なし命令列へ、`SsaTerm::TailCall` は引数レジスタおよびフレーム再配置後の直接無条件分岐 `b`（末尾ジャンプ）へ低下させる。
Perceus 参照カウントとヒープ割り当て（実行形式ではターゲットの `mmap` システムコール相当または `mmap` バンプ確保、オブジェクト出力では内蔵ランタイムと再配置）、クロージャ適用、文字列およびリスト組込ランタイム（`$rt_alloc`、`$rt_dup`、`$rt_drop`、`$rt_alloc_reuse`、`$rt_drop_reuse`、`$rt_apply1`、`$rt_append`、`$rt_str_eq`、`$rt_list_length`、`$rt_list_reverse`、`$rt_list_range`）を同バイナリ内に ARM64 機械語として生成する。

- **`aarch64-apple-darwin` (`src/native/macho.rs`)**:
  - 既定（`Exe`）: 外部の `ld` や `codesign` に頼らず、純粋 Rust だけで Mach-O 64 ビット実行可能ファイル（`MH_EXECUTE`、`__PAGEZERO`、`__TEXT`、`__DATA_CONST`、`__LINKEDIT`、`LC_LOAD_DYLINKER /usr/lib/dyld`、`LC_LOAD_DYLIB /usr/lib/libSystem.B.dylib`、`LC_MAIN`、`_write`/`_mmap`/`_exit` の `LC_DYLD_CHAINED_FIXUPS` スタブ、および純粋 Rust SHA-256 によるアドホック `LC_CODE_SIGNATURE`）を直接生成する。
  - `--emit obj`: Mach-O 64 ビット再配置可能オブジェクト（`MH_OBJECT`、`LC_SYMTAB`、`LC_DYSYMTAB`、`ARM64_RELOC_BRANCH26` / `PAGE21` / `PAGEOFF12`）を出力する。
- **`aarch64-unknown-linux-gnu` (`src/native/elf.rs`)**:
  - 既定（`Exe`）: Linux AArch64 カーネル直接システムコール（`svc #0`: `write=64`, `mmap=222`, `exit=93`）を用いる完全静的 ELF64 実行可能ファイル（`ET_EXEC`、`EM_AARCH64 = 183`、`PT_LOAD`）を直接生成し、クロスコンパイル先に C ランタイムやリンカを要求しない。
  - `--emit obj`: ELF64 再配置可能オブジェクト（`ET_REL`、`R_AARCH64_*`、`.symtab` / `.note.GNU-stack`）を出力する。

### 4. ネイティブ x86_64 バックエンド (`x86_64-unknown-linux-gnu` / `x86_64-unknown-linux-musl`)

`src/native/x86_64.rs` において、`SsaProgram` を System V AMD64 ABI（引数 `rdi`, `rsi`, `rdx`, `rcx`, `r8`, `r9`、戻り値 `rax`、スタックフレーム `rbp`/`rsp`）に従う x86_64 機械語へエンコードする。
`SsaInst::Select` は `test`/`cmp` と `cmovne` による分岐なし選択命令へ、`SsaTerm::TailCall` はスタック解放後の `jmp rel32` 末尾ジャンプへ低下させ、ランタイムルーチンと文字列リテラルも同一バイナリへ生成する。

- **`x86_64-unknown-linux-gnu` / `x86_64-unknown-linux-musl` (`src/native/elf.rs`)**:
  - 既定（`Exe`）: Linux x86_64 カーネル直接システムコール（`syscall`: `write=1`, `mmap=9`, `exit=60`）を用いる完全静的 ELF64 実行可能ファイル（`ET_EXEC`、`EM_X86_64 = 62`、`PT_LOAD`）を直接生成する。`-gnu` と `-musl` の識別用に静的ノートまたはセクション属性を備える。
  - `--emit obj`: `-gnu` では `R_X86_64_PLT32` / `R_X86_64_PC32` を用いる `ET_REL` を、`-musl` では完全静的リンク互換の非 PLT 再配置と `.note.mimoid.target` ノートを付与した `ET_REL` を出力する。

## 実装しないこと

- 動的リンク版 Linux 実行ファイル（`PT_INTERP` と `.dynsym` 経由の libc 動的ロード、将来的なリンカ拡張では [rui314/mold](https://github.com/rui314/mold) の `elf/` と `macho/` 設計を参照する）および Mach-O 公証（Notarization）用暗号署名（macOS はローカルおよび配布実行に通るアドホック `LC_CODE_SIGNATURE` を出力し、Linux は静的 `ET_EXEC` を既定とする）。
- 浮動小数点数・SIMD（NEON / AVX2）・DWARF デバッグセクションの生成。
- 任意複合型の WIT 型自動マッピング（`wasm32-wasip2` はまず `wasi:cli/run@0.2.0` とスカラー・基本出力境界を対象とする）。

## 不変条件

- I1: `TargetTriple::Wasm32Wasip1` でコンパイルされた出力は Wasm マジックヘッダ（`\0asm\x01\x00\x00\x00`）と `wasi_snapshot_preview1` インポートおよび `_start` エクスポートを持ち、`WebAssembly.validate` と WASI Preview 1 ランタイム実行を通過する。
- I2: `TargetTriple::Wasm32Wasip2` でコンパイルされた出力は Wasm Component ヘッダ（`\0asm\x0d\x00\x01\x00`）を持ち、`wasmtime` の Component 検証および実行を通過する。
- I3: `TargetTriple::Aarch64AppleDarwin` および `TargetTriple::Aarch64UnknownLinuxGnu` の出力は、実行形式（`Exe`）ではそれぞれ有効な `MH_EXECUTE`（アドホック署名付き）または `ET_EXEC` であり、オブジェクト形式（`Obj`）では有効な `MH_OBJECT` または `ET_REL` であって、`SsaInst::Select` に対する `csel` 命令と `SsaTerm::TailCall` に対する末尾ジャンプ `b` を含み、さらに外部リンカ・署名ツールを介さずに生成した `aarch64-apple-darwin` 実行可能バイナリをそのまま実行した結果が Wasm 実行結果と一致する。
- I4: `TargetTriple::X86_64UnknownLinuxGnu` および `TargetTriple::X86_64UnknownLinuxMusl` の出力は、実行形式（`Exe`）では有効な静的 ELF64 `ET_EXEC` であり、オブジェクト形式（`Obj`）では有効な `ET_REL` であって、`SsaInst::Select` に対する `cmov` ファミリ命令と `SsaTerm::TailCall` に対する末尾ジャンプ `jmp` を含み、`objdump` の解析を通過する。
- I5: すべての新ターゲット実装後も `Cargo.toml` の `[dependencies]` は空であり、`cargo test --workspace --locked --all-targets`、Clippy、fmt、および利用可能な全 Rust コンパイルターゲット（`wasm32-wasip1` を含む）でのチェックを通過し、`mimoid.wasm` からもクロスターゲット出力を生成できる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 空のモジュール JSON（`--target` 全 7 種） | 各ターゲットの正当なヘッダを持つ最小モジュール／コンポーネント／実行ファイル（または `.o`）を出力する | I1, I2, I3, I4, I5 |
| `main() = 89` 等の純粋計算・`Select`・`TailCall` を含むモジュール（`wasm32-wasip1`） | `wasi_snapshot_preview1` 経由で `"89\n"` を出力して終了コード 0 で終了する | I1 |
| 同モジュール（`wasm32-wasip2`） | `wasi:cli/run` コンポーネントとして `wasmtime` 上で正常終了し `"89\n"` を出力する | I2 |
| `examples/showcase.emet`（`aarch64-apple-darwin`） | `csel` と `b` を含む Mach-O バイナリを単体生成し、生成物をそのまま直接実行して `89`（および公開関数の期待値）を返す | I3 |
| `examples/showcase.emet`（`aarch64-unknown-linux-gnu`） | 静的 ELF64 `EM_AARCH64` `ET_EXEC` と `ET_REL` `.o` を単体生成し、`objdump -d` が `csel` と `b` を正しく逆アセンブルする | I3 |
| `examples/showcase.emet`（`x86_64-unknown-linux-gnu` / `musl`） | 静的 ELF64 `EM_X86_64` `ET_EXEC` と `ET_REL` `.o` を単体生成し、`objdump -d` が `cmov` と `jmp` を正しく逆アセンブルする | I4 |

## 受けいれ条件

- A1: `mimoid compile ... --target <triple>` および `emetc ... --target <triple>` で第 1 級ターゲット 7 種すべてを単一バイナリのクロスコンパイルとして外部リンカや C コンパイラなしで出力できる。
- A2: `wasm32-wasip1` の出力を `node:wasi` および `wasmtime` で実行し、`wasm32-wasip2` の出力を `wasmtime` で実行して期待出力と終了コード 0 を確かめる。
- A3: 外部ツールチェーンを一切呼ばず `mimoid` が直接生成した `aarch64-apple-darwin` 実行ファイルをそのまま実機実行（`chmod +x` のみ）して期待出力を得ること、および `aarch64-unknown-linux-gnu`、`x86_64-unknown-linux-gnu`、`x86_64-unknown-linux-musl` の実行ファイル・`.o` 出力が `/usr/bin/objdump` の逆アセンブルと再配置検査を通ることを確かめる。
- A4: `cargo fmt --all -- --check`、`cargo clippy --workspace --locked --all-targets -- -D warnings`、`cargo test --workspace --locked --all-targets`、および `adr-guard` がすべて通る。

## テスト設計

- `tests/poc_adr0003.rs` に不変条件 `adr0003_i1_...` 〜 `adr0003_i5_...` を検証する結合テストを追加する（先行して失敗を確認した上で各ターゲットを実装する）。
- 各ターゲット実装の完了ごとに、実機上の `node` / `wasmtime` / `/usr/bin/objdump` および直接実行（`aarch64-apple-darwin`）を使って生成バイナリの正当性と実行結果を確かめる。

## トレードオフ

- 外部リンカ（`ld`/`clang`）や `codesign` を使わず純粋 Rust で静的 ELF64 `ET_EXEC` およびアドホック署名付き Mach-O `MH_EXECUTE` を直接生成することで、どのプラットフォームからでも（WebAssembly 版コンパイラ `mimoid.wasm` からも）Go と同様に `--target` を変えるだけで即座にクロスビルドが完了する。一方、既存 C オブジェクトとリンクする用途も `--emit obj` として残す。
- `wasm32-wasip2` で外部 `wasm-tools` クレートへ依存せず最小の Component Model エンコーダを自前実装することで、`Cargo.toml` の依存ゼロ制約と全ターゲット横断ビルドの高速性を維持する一方、対応する WIT インターフェースは段階的に拡張する前提とする。

## 参考文献

- [ADR 0002](0002-emet-wasm-poc.md)
- [仕様案](../../docs/research/backend-specification-draft.md)
- [対象言語とバックエンド構成の調査](../../docs/research/target-languages-and-backend-architecture.md)
- WebAssembly Component Model Binary Format: <https://github.com/WebAssembly/component-model/blob/main/design/mvp/Binary.md>
- ELF64 / System V AMD64 & AAPCS64 ABI / Apple Mach-O File Format Specifications
- [rui314/mold](https://github.com/rui314/mold)（`Cargo.toml`、`elf/chunks/`、`macho/chunks/`）
