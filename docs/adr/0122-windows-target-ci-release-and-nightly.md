# ADR 0122: Windows ターゲット（x86_64-pc-windows-gnu / x86_64-pc-windows-msvc）と CI・リリース・夜間検証の追加

Status: superseded [{"by":["docs/adr/0151-ci-issue-reporting-formal-checks-and-conformance-fixes.md"],"part":"A3 の Windows 配布物の同梱範囲（上流 peg-hs / libpeghs の Windows 対応まで mimoid.exe・mimoid.wasm のみ）"}]

## 文脈

`mimoid` は現在、WebAssembly 3 ターゲットと UNIX 系ネイティブ 4 ターゲットの計 7 ターゲットを Tier-1 としてサポートしているが、Windows 向けターゲットが存在しない。そのため、Windows 環境でのネイティブコード生成、リリース配布物の提供、および Windows 上での継続的なテスト検証が行えていない。

本 ADR では、`x86_64-pc-windows-gnu` と `x86_64-pc-windows-msvc` の 2 ターゲットを `mimoid` に追加する設計を定める。あわせて、CI でのクロスチェックと `windows-latest` 検証、リリースワークフローへの Windows ビルド追加、および夜間フルテストと Windows ネイティブ実行検証を担うワークフローの新設を規定する。

## 調査した事項

`crates/mimoid-ir/src/options.rs` の `TargetTriple`（`L12-L90`）は現在 7 つのバリアントを持ち、`TargetTriple::all()`（`L27-L37`）が `[Self; 7]` を返し、`default_extension`（`L81-L89`）が Wasm 系に `"wasm"`、ネイティブ系に `"o"` を返している。

`crates/mimoid-native/src/lib.rs` の `NativeOsKind`（`L764-L768`）は `Darwin`、`LinuxGnu`、`LinuxMusl` の 3 種類のみを定義しており、`emit_native_with_options_profiled`（`L1265-L1366`）は Mach-O と ELF のみを出力する。また、`build_ar_archive`（`L1393-L1457`）は Darwin の BSD 拡張形式と ELF 系の GNU/SysV 形式の `ar` アーカイブを生成している。

`crates/mimoid-native/src/x86_64.rs` は System V AMD64 ABI を前提としており、引数レジスタ `ARG_REGS` を `[RDI, RSI, RDX, RCX, R8, R9]`（`L45`）、`X86_64_REGALLOC_CFG` を `caller_saved: &[R10, R11]`、`callee_saved: &[RBX, R12, R13, R14, R15]`、`direct_tail_arg_limit: 6`（`L4100-L4104`）と定義している。さらに、ランタイムのアリーナ確保（`L1017-L1072`）と解放（`L1611-L1631`）、およびエントリポイントの標準出力・プロセス終了（`L4005-L4089`）は Linux の `syscall` 命令（`__NR_mmap`、`sys_write`、`sys_exit`）または `calloc` を直接呼び出している。

`.github/workflows/ci.yml` では、`rust` ジョブの `matrix.os` が `[ubuntu-latest, macos-15]`（`L93`）であり、`Check Tier-1 targets`（`L115-L131`）は Linux/macOS/Wasm の 7 ターゲットのみを `cargo check` している。

`.github/workflows/compiler-release.yml` では、`bundle` ジョブの `matrix.include` が `ubuntu-24.04`（`x86_64-unknown-linux-gnu`）と `macos-15`（`aarch64-apple-darwin`）の 2 環境（`L33-L39`）であり、`scripts/build-compiler.sh` と `scripts/package-compilers.sh` は POSIX シェルと `.tar.gz` 形式を前提としている（`scripts/package-compilers.sh:L22-L25`、`L62-L64`）。なお、夜間検証用のワークフローは `.github/workflows/` にまだ存在しない。

## 実装すること

まず、`crates/mimoid-ir/src/options.rs` の `TargetTriple` に `X86_64PcWindowsGnu`（`"x86_64-pc-windows-gnu"`）と `X86_64PcWindowsMsvc`（`"x86_64-pc-windows-msvc"`）を追加し、Tier-1 ターゲットを全 9 ターゲットに拡張する。`is_native()` は両ターゲットで `true` を返し、`default_extension()` は `"obj"` を返す。

次に、`crates/mimoid-native/src/coff.rs` を新設し、COFF x86_64（`IMAGE_FILE_MACHINE_AMD64` = `0x8664`）の再配置可能オブジェクトファイル（`.obj`）を出力する。セクションヘッダ（`.text`、`.rdata`、`.bss`）、COFF シンボルテーブル、文字列テーブル、および `IMAGE_REL_AMD64_REL32`（`0x0004`）再配置エントリを生成し、`EmitKind::StaticLib` に対しては既存の GNU `ar` 形式で `mimoid_mod.obj` を格納した静的アーカイブ（`.a` / `.lib`）を出力する。

あわせて、`crates/mimoid-native/src/lib.rs` の `NativeOsKind` に `WindowsGnu` と `WindowsMsvc` を追加し、`x86_64.rs` に Win64 ABI（Microsoft x64 calling convention）を実装する。Win64 ABI では先頭 4 引数に `RCX, RDX, R8, R9` を用い、呼び出し前に 32 バイトの shadow space を確保し、`RSP` を 16 バイト境界に揃える。`RSI` と `RDI` は callee-saved レジスタとして退避・復元対象に含め、レジスタ割り当ての `direct_tail_arg_limit` は `4` とする。

Windows ランタイムについては、`x86_64.rs` で Win32 API 呼び出しと C ランタイム呼び出しを適切に生成する。ヒープ管理は `VirtualAlloc` / `VirtualFree` による 8 ビンフリーリストおよび 16 MiB アリーナ（またはライブラリ埋め込み時の `calloc` / `free`）を使用し、実行時出力と終了は `GetStdHandle`、`WriteFile`、`ExitProcess` を用いる。実行可能ファイル（`EmitKind::Auto` / `EmitKind::Exe`）および共有ライブラリ（`EmitKind::SharedLib`）の出力では、生成した COFF オブジェクトをシステムのリンクドライバ（GNU 環境では `gcc`/`lld`、MSVC 環境では `link.exe`/`lld-link`）または内蔵リンカ拡張と接続して `.exe` / `.dll` を生成する。

最後に、GitHub Actions ワークフローを更新・新設する。`.github/workflows/ci.yml` では `Check Tier-1 targets` に `x86_64-pc-windows-gnu` と `x86_64-pc-windows-msvc` を追加し、`rust` ジョブに `windows-latest` を加えてビルド・単体テストを実行する。`.github/workflows/compiler-release.yml` では `windows-latest`（`x86_64-pc-windows-msvc`）を `matrix.include` に追加し、`.exe` を含む Windows 向け配布アーカイブ（`.zip`）と `.sha256` を生成する。さらに `.github/workflows/nightly.yml`（`schedule` cron および `workflow_dispatch`）を新設し、`windows-latest` 上での夜間フルテストおよび生成した Windows バイナリのネイティブ実行検証を実行する。

## 実装しないこと

ARM64 Windows（`aarch64-pc-windows-msvc`）および 32 ビット x86 Windows（`i686-pc-windows-*`）は本 ADR の対象外とする。また、Windows 向けの純粋 Rust 製 PE/PE+ 自己完結リンカ（外部リンカに一切依存しない `.exe` 直接出力）の新規実装は行わず、COFF `.obj` 出力とシステムリンカ連携を基本とする。

## 型とデータ構造

`crates/mimoid-ir/src/options.rs` の `TargetTriple` に次の 2 バリアントを追加する。

```rust
pub enum TargetTriple {
    #[default]
    Wasm32UnknownUnknown,
    Wasm32Wasip1,
    Wasm32Wasip2,
    Aarch64AppleDarwin,
    Aarch64UnknownLinuxGnu,
    X86_64UnknownLinuxGnu,
    X86_64UnknownLinuxMusl,
    X86_64PcWindowsGnu,
    X86_64PcWindowsMsvc,
}
```

`TargetTriple::all()` の戻り値型は `[Self; 7]` から `[Self; 9]` に変更し、`parse`、`as_str`、`is_native`、`default_extension` に 2 バリアントを追加する。

`crates/mimoid-native/src/lib.rs` の `NativeOsKind` に次の 2 バリアントを追加し、`is_windows()` ヘルパメソッドを設ける。

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeOsKind {
    Darwin,
    LinuxGnu,
    LinuxMusl,
    WindowsGnu,
    WindowsMsvc,
}
```

`crates/mimoid-native/src/coff.rs` では、`NativeObject` から COFF x86_64 オブジェクトバイト列を生成する公開関数 `emit_coff_obj(obj: &NativeObject, os: NativeOsKind) -> Vec<u8>` を定義する。

## 不変条件

- I1: `TargetTriple::all()` は重複のない 9 要素を返し、すべての要素で `TargetTriple::parse(t.as_str()) == Ok(t)` が成り立つ。
- I2: `TargetTriple::X86_64PcWindowsGnu` と `TargetTriple::X86_64PcWindowsMsvc` はともに `is_native() == true` かつ `default_extension() == "obj"` を返す。
- I3: `emit_coff_obj` が出力するバイト列の先頭 2 バイトは `0x64, 0x86`（`IMAGE_FILE_MACHINE_AMD64` リトルエンディアン）であり、セクションヘッダ数・シンボルテーブルオフセット・再配置オフセットはすべてバイト列長を超えない。
- I4: `NativeOsKind::WindowsGnu` および `NativeOsKind::WindowsMsvc` で `x86_64.rs` が生成する関数呼び出し前後において、`RSP` は 16 バイト境界に揃い、呼び出し直前に 32 バイト以上の shadow space が確保される。
- I5: Win64 ABI で生成された関数プロローグ・エピローグは、`RSI`・`RDI` を使用する場合に必ずスタックへ退避し、返却前に復元する。
- I6: Windows 向け `EmitKind::StaticLib` 出力は `!<arch>\n` で始まり、メンバー名に `mimoid_mod.obj/` とグローバルシンボルテーブル `/` を含む有効な `ar` アーカイブである。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `TargetTriple::all()` 全要素 | 9 要素すべてで `parse(as_str()) == Ok(self)` | I1 |
| `X86_64PcWindowsGnu` / `X86_64PcWindowsMsvc` | `is_native() == true`, `default_extension() == "obj"` | I2 |
| 空の関数・空の `.rodata` を持つ `NativeObject` に対する `emit_coff_obj` | 有効な COFF ヘッダ（`0x8664`）と整合したオフセット | I3 |
| 0 引数・4 引数・6 引数（境界超え）関数呼び出し（Win64） | 32B shadow space 確保、16B アラインメント、第 5・6 引数のスタック渡し | I4 |
| `RSI`/`RDI` を消費する関数（Win64） | プロローグで退避、エピローグで復元 | I5 |
| Windows ターゲットでの `EmitKind::StaticLib` 出力 | `!<arch>\n` ヘッダと `mimoid_mod.obj/` メンバーを含む | I6 |

## 受けいれ条件

- A1: `TargetTriple::parse("x86_64-pc-windows-gnu")` および `TargetTriple::parse("x86_64-pc-windows-msvc")` が成功し、`cargo test --workspace` 上で COFF オブジェクト生成と Win64 コード生成の単体テストがすべて通る。
- A2: `.github/workflows/ci.yml` の `Check Tier-1 targets` が Windows 2 ターゲットを含む 9 ターゲットの `cargo check` を通過し、`windows-latest` マトリクスで `cargo test --workspace --locked --all-targets` が成功する。
- A3: `.github/workflows/compiler-release.yml` が `windows-latest` で `mimoid.exe`・`emet-parse.exe`・`mimoid.wasm` および各言語フロントエンドをビルドし、配布アーカイブと `.sha256` を生成する。
- A4: `.github/workflows/nightly.yml` が `schedule` と `workflow_dispatch` で起動し、`windows-latest` 上でフルテストと生成した Windows ネイティブ実行ファイルの実行結果検証（終了コードおよび標準出力）を完了する。

## テスト設計

不変条件と受けいれ条件を検証するため、単体テストおよび結合テストを次の命名規則で追加する。

- `adr0122_i1_target_triple_all_nine_roundtrip`: `TargetTriple::all()` が 9 要素を返し、全要素で `parse(as_str())` が往復することを検証する。
- `adr0122_i2_windows_targets_are_native_with_obj_ext`: Windows 2 ターゲットの `is_native()` と `default_extension()` を検証する。
- `adr0122_i3_coff_obj_header_sections_and_relocs`: 空および複数セクション・再配置を含む `NativeObject` に対して `emit_coff_obj` が有効な COFF バイト列を生成することを検証する。
- `adr0122_i4_i5_win64_abi_shadow_space_alignment_and_callee_saved`: Win64 ABI で生成された機械語列に 32 バイト shadow space 確保、`RCX/RDX/R8/R9` 引数配置、および `RSI/RDI` 退避・復元が含まれることを検証する。
- `adr0122_i6_windows_staticlib_ar_archive`: Windows ターゲットでの `EmitKind::StaticLib` 出力が `!<arch>\n` と `mimoid_mod.obj/` を含むことを検証する。
- `adr0122_a4_windows_native_execution_smoke`（Windows 上または `nightly.yml` で実行）: Windows ターゲット向けにコンパイル・リンクした実行ファイルを実行し、期待する標準出力と終了コード `0` を検証する。

## トレードオフ

PE/PE+ 実行ファイルを純粋 Rust で直接出力する実装を見送り、COFF `.obj` 出力とシステムリンカ（`gcc`/`lld-link`/`link.exe`）連携を採用した理由は、Windows のインポートライブラリ（`kernel32.lib` 等）および Import Address Table 構築の複雑さを避け、早期に安定動作する Windows バイナリを得るためである。将来的に完全スタンドアロンの PE 直接出力が必要になった場合は、`coff.rs` を拡張する形で別 ADR として切り出せる。

また、Windows フルテストとネイティブ実行検証を PR ごとの `ci.yml` ではなく新設の `nightly.yml` に分離した理由は、`ci.yml` の 5 分タイムアウトと CI 予算（`bin/check-ci-budget`）を超過させないためである。PR 時には `ci.yml` で 9 ターゲットの型検査と `windows-latest` の Rust ワークスペース単体テストを保証し、重い結合・実行検証は夜間に網羅する。

## 参考文献

- Microsoft Learn, "x64 calling convention" (`https://learn.microsoft.com/en-us/cpp/build/x64-calling-convention`)
- Microsoft Learn, "PE Format (COFF Object File Format)" (`https://learn.microsoft.com/en-us/windows/win32/debug/pe-format`)
- `crates/mimoid-ir/src/options.rs`（`TargetTriple` 定義）
- `crates/mimoid-native/src/lib.rs`（`NativeOsKind`, `build_ar_archive`, `emit_native_with_options_profiled`）
- `crates/mimoid-native/src/x86_64.rs`（System V x86_64 コード生成とランタイムヘルパ）
- `.github/workflows/ci.yml`、`.github/workflows/compiler-release.yml`、`scripts/build-compiler.sh`、`scripts/package-compilers.sh`
