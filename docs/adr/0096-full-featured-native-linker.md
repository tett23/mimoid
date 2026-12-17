# ADR 0096: フル機能ネイティブリンカの拡張と純粋 Rust 結合パイプライン

Status: accepted

## 文脈

[ADR 0003](0003-tier1-build-targets.md) により、`mimoid` は外部ツールチェーンに頼らず単一モジュールから静的 ELF64 実行ファイル (`ET_EXEC`) およびアドホック署名付き Mach-O 実行ファイル (`MH_EXECUTE`) を直接生成できるようになった。さらに [ADR 0018](0018-host-effects-metering-and-embed-abi.md) では、単一オブジェクトを包む静的アーカイブ (`StaticLib`) および自己完結の共有ライブラリ (`ET_DYN`、`MH_DYLIB`) の出力も追加された。

しかし、現在の `src/native/` 配下のバイナリ生成は単一の `NativeObject` しか扱えず、複数の再配置可能オブジェクト (`.o`) の結合、静的アーカイブ (`.a`) のオンデマンド解決、外部共有ライブラリ (`.so`、`.dylib`、`.tbd`) との動的リンク、セクション GC (`--gc-sections` や `-dead_strip`)、および Identical Code Folding (ICF) を備えていない。そのため、複数オブジェクト結合や外部 C ライブラリ連携は [ADR 0010](0010-mold-native-link-boundary.md) で分離した独立クレート `linker/` (`mimoid-link`) のサブプロセス起動に依存している。

このサブプロセス分離は、`mimoid` 本体の無依存性を守る一方で、`mimoid.wasm` (WASI 環境) やライブラリ組み込み API から複数オブジェクト結合や動的リンクを実行できない制約を生む。本 ADR では、ルートワークスペースの `[dependencies]` ゼロ制約と `linker/` クレート境界を維持したまま、`rui314/mold` の `elf/` および `macho/` チャンク構造とパス設計を参照し、純粋 Rust によるフル機能ネイティブリンカを `src/native/` へ段階的に統合する設計を定める。

## 調査した事項

現行 `mimoid` リポジトリおよびローカルの `/Users/tett23/repositories/src/github.com/rui314/mold` を調査し、以下の一次事実を確認した。

### `mimoid` 現行のネイティブ出力と `linker/` 境界

- **ルートクレートの無依存制約 ([Cargo.toml](../../Cargo.toml))**: 1–14 行には `[workspace]` セクションがなく `[dependencies]` も空であり、`[features]` は `default = ["emet-frontend"]`、`emet-frontend = []`、`c-abi = []` のみを定義する。
- **単一オブジェクト前提の生成境界 ([src/native/mod.rs](../../src/native/mod.rs))**: 640–648 行の `NativeObject` は単一モジュール単位の `text`、`rodata`、`data_size`、`symbols`、`relocs`、`extern_imports`、`entry_offset` を保持し、1092–1165 行で `emit_macho_*`、`emit_elf_*`、および `build_ar_archive` へ単一入力として渡される。
- **ELF64 生成の現行範囲 ([src/native/elf.rs](../../src/native/elf.rs))**: 43–220 行の `emit_elf_exe` は 3 個のプログラムヘッダ (`PT_LOAD(RX)`、`PT_LOAD(RW)`、`PT_NOTE`) を持つ静的 `ET_EXEC` を出力し、223–280 行の `emit_elf_dylib` は単一オブジェクト向けの自己完結 `ET_DYN` を出力し、551–620 行の `emit_elf_obj` は `ET_REL` を出力する。複数入力の結合、`.got` と `.plt` の合成、セクション GC、および ICF は存在しない。
- **Mach-O 生成の現行範囲 ([src/native/macho.rs](../../src/native/macho.rs))**: 27–150 行の `emit_macho_obj` は `MH_OBJECT` を出力し、317–500 行および 690–780 行の `emit_macho_image` は `__TEXT,__stubs`、`LC_DYLD_CHAINED_FIXUPS`、`LC_DYLD_EXPORTS_TRIE`、および SHA-256 アドホック `LC_CODE_SIGNATURE` を出力する。ただし単一 `NativeObject` の再配置しか処理せず、外部入力の解析、`-dead_strip`、および ICF を持たない。
- **`linker/` クレートと CLI 境界 ([linker/Cargo.toml](../../linker/Cargo.toml)、[linker/src/lib.rs](../../linker/src/lib.rs)、[src/main.rs](../../src/main.rs))**: `linker/Cargo.toml` の 1–14 行はルート外独立クレート `mimoid-link` として `rui314/mold` の固定リビジョン `84882dcf3a014be860bdbb0bacf01c02477f4825` から `mold-elf` 系と `mold-macho` 系の 6 クレートへ依存する。`linker/src/lib.rs` の 7–194 行は `MOLD_NO_FORK=1` と `--no-fork` を補って `mold_macho::driver::main` または `mold_elf::driver::main` を呼び出し、`src/main.rs` の 556–590 行と 689–710 行は `--linker mold` 時のみ一時 `.o` を経由して `mimoid-link` を起動し、`--linker internal` と `--link-input` の併用を拒否する。

### `rui314/mold` の ELF および Mach-O 実装構造

- **ELF GOT と PLT ([elf/chunks/got.rs](file:///Users/tett23/repositories/src/github.com/rui314/mold/elf/chunks/got.rs)、[elf/chunks/plt.rs](file:///Users/tett23/repositories/src/github.com/rui314/mold/elf/chunks/plt.rs))**: `GotSection` (`elf/chunks/got.rs` 16–90 行) は RELRO 対象の `.got` を管理し、通常 GOT と TLS スロットを順次割り当てる。`PltSection` (`elf/chunks/plt.rs` 16–90 行) は `add_symbol` で `.dynsym` へシンボルを登録し、`copy_buf` でターゲット固有の PLT ヘッダとエントリを書き込む。
- **ELF セクション GC ([elf/gc_sections.rs](file:///Users/tett23/repositories/src/github.com/rui314/mold/elf/gc_sections.rs))**: 16–90 行の `should_keep` と `collect_root_set` は `SHF_GNU_RETAIN`、`SHT_NOTE`、`.init_array`、`.fini_array` 等およびエントリポイントをルート集合とし、再配置辺を辿るマークスイープで未到達の `SHF_ALLOC` セクションを回収する。
- **ELF ICF ([elf/icf.rs](file:///Users/tett23/repositories/src/github.com/rui314/mold/elf/icf.rs))**: 1–90 行は読み取り専用セクションの内容、フラグ、および再配置先セクションのハッシュを `SipHash13_128` で深さを増しながら反復伝播させ、一意ハッシュ数が増えなくなるまで繰り返すことで相互再帰を含む同一セクションを統合する。
- **Mach-O GOT と Stubs ([macho/chunks/got.rs](file:///Users/tett23/repositories/src/github.com/rui314/mold/macho/chunks/got.rs)、[macho/chunks/stubs.rs](file:///Users/tett23/repositories/src/github.com/rui314/mold/macho/chunks/stubs.rs))**: `GotSection` (`macho/chunks/got.rs` 24–90 行) は `__DATA,__got` (`S_NON_LAZY_SYMBOL_POINTERS`) を管理し、イメージ内シンボルには rebase を、外部シンボルには bind または chained fixups を設定する。`StubsSection` (`macho/chunks/stubs.rs` 18–90 行) は `__TEXT,__stubs` (`S_SYMBOL_STUBS`) を管理し、遅延バインドを使わない構成では GOT スロット経由で分岐する。
- **Mach-O Chained Fixups と Code Signature ([macho/chunks/chained_fixups.rs](file:///Users/tett23/repositories/src/github.com/rui314/mold/macho/chunks/chained_fixups.rs)、[macho/chunks/code_signature.rs](file:///Users/tett23/repositories/src/github.com/rui314/mold/macho/chunks/code_signature.rs))**: `ChainedFixupsSection` (`macho/chunks/chained_fixups.rs` 40–100 行) はページ単位のリンクトリストとして rebase と bind の 64 ビットワードを埋め込み、重複排除したインポート表 (`ImportOrdinals`) を生成する。`CodeSignatureSection` (`macho/chunks/code_signature.rs` 33–100 行) は出力ファイル末尾に 4 KiB ページ単位の SHA-256 ハッシュ列を収めたビッグエンディアンの CodeDirectory を配置する。
- **Mach-O Dead Stripping と ICF ([macho/dead_strip.rs](file:///Users/tett23/repositories/src/github.com/rui314/mold/macho/dead_strip.rs)、[macho/icf.rs](file:///Users/tett23/repositories/src/github.com/rui314/mold/macho/icf.rs))**: `dead_strip` (`macho/dead_strip.rs` 50–90 行) は `MH_SUBSECTIONS_VIA_SYMBOLS` に従いセクションをシンボル境界でサブセクション分割して未到達要素を除去する。`macho/icf.rs` の 1–90 行は `__TEXT,__text` の関数サブセクションに対し、呼び出しやジャンプ以外の参照を受けず非エクスポートの候補を `SipHash13_128` の反復ハッシュで畳み込む。

## 実装すること

本 ADR では、ルートクレートの無依存制約と WASI 互換性を保ちながら、`src/native/linker/` 配下へ純粋 Rust のフル機能ネイティブリンカパイプラインを構築する。

### 1. クレート境界と `linker/` (`mimoid-link`) の位置づけ

ルートの [Cargo.toml](../../Cargo.toml) は `[dependencies]` を空のまま維持し、新規に外部クレートを導入しない。リンカの全機能は `std` のみを用いて `src/native/linker/` に実装するため、`wasm32-wasip1` を含む全 7 ターゲットのクロスコンパイルおよび `mimoid.wasm` 上でのインメモリ複数オブジェクト結合がそのまま可能になる。

独立クレート `linker/` (`mimoid-link`) はルートワークスペースへ編入せず、当面は `--linker mold` 指定時の比較基準および未実装オプション向けフォールバック境界として維持する。内部リンカ (`--linker internal`) が本 ADR の全受けいれ条件を満たした後も、`linker/` との出力検証やベンチマーク対照に利用できる状態を保つ。

### 2. 入力パーサとシンボル解決 (`src/native/linker/input.rs`、`symtab.rs`)

複数の入力形態を統一的に扱うため、ELF64 `ET_REL`、Mach-O `MH_OBJECT`、`ar` (`!<arch>\n`) 静的アーカイブ、ELF64 `ET_DYN` 共有オブジェクト、Mach-O `MH_DYLIB`、および macOS SDK のテキストベース `.tbd` スタブを解析する純粋 Rust パーサを実装する。既存の `NativeObject` も同一のリンカ中間表現 (`LinkInputUnit`) へ直接変換し、ディスク上の `.o` や `.a` とメモリ上の `mimoid` 生成オブジェクトを区別なく結合できるようにする。

シンボル解決では、グローバル定義、弱定義 (`STB_WEAK`、`N_WEAK_DEF`)、コモンシンボル、および動的インポートを優先順位規則に従って単一テーブルへ統合する。静的アーカイブに対しては未定義シンボルを解決するメンバーだけをオンデマンドで取り込み、不要なオブジェクトの混入を防ぐ。

### 3. セクション GC とセーフ ICF (`src/native/linker/gc.rs`、`icf.rs`)

セクション GC は、ELF では入力セクション単位、Mach-O では `MH_SUBSECTIONS_VIA_SYMBOLS` に基づくサブセクション単位で到達可能性を判定する。エントリポイント、エクスポートシンボル、`.init_array` や `__mod_init_func` などの初期化セクション、および `SHF_GNU_RETAIN` や `S_ATTR_NO_DEAD_STRIP` をルート集合とし、再配置辺を幅優先で辿って到達不能な領域を除去する。

ICF は読み取り専用コードセクションを対象に、命令バイト列、セクション属性、および再配置先セクションの識別子を純粋 Rust 実装の 128 ビットハッシュで反復伝播させて同一関数群を統合する。関数ポインタ比較の安全性を損なわないよう、呼び出しと分岐以外の再配置参照を受けるシンボルおよび外部エクスポートシンボルは統合対象から外すセーフ ICF を既定とする。

### 4. 合成チャンクと再配置エンジン (`src/native/linker/elf_link.rs`、`macho_link.rs`)

ELF64 バックエンドでは、静的実行ファイル (`ET_EXEC`) に加えて動的実行ファイル (`PT_INTERP` 付きの `ET_DYN` / PIE) および共有ライブラリ (`ET_DYN`) を複数入力から構築する。合成セクションとして `.got` (RELRO 配置)、`.got.plt`、`.plt`、`.dynsym`、`.dynstr`、`.gnu.hash`、`.rela.dyn`、`.rela.plt`、および `.dynamic` を生成し、AArch64 と x86_64 の主要再配置 (`CALL26`、`JUMP26`、`ADR_PREL_PG_HI21`、`ADD_ABS_LO12_NC`、`ADR_GOT_PAGE`、`LD64_GOT_LO12_NC`、`PLT32`、`PC32`、`GOTPCREL`、`REX_GOTPCRELX`) を解決する。

Mach-O バックエンドでは、統合後の `__TEXT`、`__DATA_CONST`、`__DATA`、および `__LINKEDIT` セグメントを構築し、`__DATA_CONST,__got`、`__TEXT,__stubs`、ページ単位チェーン形式の `LC_DYLD_CHAINED_FIXUPS` (rebase と bind)、`LC_DYLD_EXPORTS_TRIE`、およびファイル末尾の SHA-256 アドホック `LC_CODE_SIGNATURE` を出力する。AArch64 Mach-O 再配置 (`ARM64_RELOC_BRANCH26`、`PAGE21`、`PAGEOFF12`、`GOT_LOAD_PAGE21`、`GOT_LOAD_PAGEOFF12`、`UNSIGNED`) を複数入力に対して正確に適用する。

### 5. `CompileOptions` と CLI の拡張 ([src/lib.rs](../../src/lib.rs)、[src/main.rs](../../src/main.rs))

`CompileOptions` および `mimoid compile` CLI で、`--linker internal`（既定）のまま `--link-input <path>`、`-L <dir>`、`-l <name>`、`--gc-sections`、`--no-gc-sections`、および `--icf <safe|none>` を受け付けるように拡張する。単一の `NativeObject` のみで追加リンク入力や GC/ICF 指定がない場合は既存の軽量経路も維持し、既存の単一モジュールビルド性能を劣化させない。

## 実装しないこと

- ルートの [Cargo.toml](../../Cargo.toml) への外部クレート依存 (`[dependencies]`) の追加、および `linker/` クレートのルートワークスペース編入。
- DWARF デバッグセクションの結合および圧縮、`.eh_frame` を用いた C++ 例外テーブル再構築、LTO プラグイン連携、ならびに汎用リンカスクリプトのインタプリタ。
- Apple 公証 (Notarization) 用の暗号署名証明書処理（カーネル実行に必要な SHA-256 アドホック `LC_CODE_SIGNATURE` のみを生成する）。
- `linker/` (`mimoid-link`) の即時削除（`--linker mold` との差分検証期間中は維持する）。

## 型とデータ構造

`src/native/linker/mod.rs` に以下のコア型を定義し、ターゲット形式と出力種別の差異をデータ構造で表現する。

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkTargetFormat {
    Elf64Aarch64,
    Elf64X86_64,
    MachoArm64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkOutputKind {
    StaticExecutable,
    DynamicExecutable,
    SharedLibrary,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IcfMode {
    None,
    Safe,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkConfig {
    pub format: LinkTargetFormat,
    pub output_kind: LinkOutputKind,
    pub entry_symbol: String,
    pub gc_sections: bool,
    pub icf: IcfMode,
    pub library_paths: Vec<String>,
    pub libraries: Vec<String>,
    pub syslibroot: Option<String>,
}

#[derive(Debug, Clone)]
pub enum LinkInput {
    InMemory(NativeObject),
    Bytes { name: String, data: Vec<u8> },
}

#[derive(Debug, Clone)]
pub struct LinkSection {
    pub id: usize,
    pub unit_id: usize,
    pub name: String,
    pub segment: String,
    pub align: u64,
    pub flags: u64,
    pub data: Vec<u8>,
    pub relocs: Vec<LinkReloc>,
    pub is_alloc: bool,
    pub is_exec: bool,
    pub is_write: bool,
    pub keep: bool,
    pub alive: bool,
    pub folded_into: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct LinkReloc {
    pub offset: u64,
    pub kind: LinkRelocKind,
    pub symbol_id: usize,
    pub addend: i64,
}
```

## CLI の呼び出しとヘルプ

`mimoid compile` は `--linker internal` のまま複数オブジェクトとライブラリを結合できる。

```sh
mimoid compile app.mcor \
  --target aarch64-apple-darwin \
  --emit exe \
  --linker internal \
  --link-input driver.o \
  --link-input libhelper.a \
  --gc-sections \
  --icf safe \
  -l System \
  -o app
```

`mimoid compile --help` のリンカ関連表示は次の項目を含む。

```text
  --linker <internal|mold>    Native linker backend (default: internal)
  --link-input <path>         Additional .o, .a, .so, .dylib, or .tbd input (repeatable)
  --gc-sections               Remove unreachable sections/subsections
  --no-gc-sections            Keep all input sections
  --icf <safe|none>           Identical code folding mode (default: none)
  -L <dir>                    Add library search directory (repeatable)
  -l <name>                   Link library by name (repeatable)
```

## 不変条件

- I1: ルートの [Cargo.toml](../../Cargo.toml) の `[dependencies]` は空のまま維持され、`wasm32-wasip1` を含む全 7 ターゲットのコンパイルおよび追加リンク入力なしの既存単一モジュール出力が回帰なく通過する。
- I2: 複数オブジェクト結合と静的アーカイブ解決において、未定義シンボルを解決するアーカイブメンバーのみが取り込まれ、未参照メンバーは出力に含まれず、解決不能な未定義シンボルが残る場合は明示的なエラーで失敗する。
- I3: 動的リンク出力 (ELF64 の `PT_INTERP`、`.got`、`.plt`、`.dynsym` および Mach-O の `__got`、`__stubs`、`LC_DYLD_CHAINED_FIXUPS`、`LC_CODE_SIGNATURE`) は、外部ライブラリシンボルへの呼び出しを GOT と Stub 経由で解決し、ホスト実機実行または `objdump` 検査を通過する。
- I4: `--gc-sections` 有効時はルートから到達不能な入力セクションまたはサブセクションが出力から除去され、`--icf safe` 有効時はアドレス非取得の同一読み取り専用コードセクションが単一実体へ統合される一方、アドレス取得対象シンボルは統合されない。
- I5: 同一の `LinkInput` 列と `LinkConfig` に対して出力されるバイナリバイト列は常に決定論的に一致する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 追加 `--link-input` なしの単一 `NativeObject` (全ターゲット) | 既存と互換のバイナリが出力され、`[dependencies]` は空である | I1 |
| 空のセクションを持つ `.o` またはエントリシンボル欠落入力 | パニックせず構造化リンクエラーを返す | I2 |
| `main.o`、必要メンバーと不要メンバーを含む `lib.a` | 必要メンバーのみ結合され、不要メンバーのシンボルは出力に含まれない | I2 |
| 外部共有ライブラリ関数 (`_write` や `puts` 等) を呼ぶ複数 `.o` | GOT、Stub/PLT、および動的再配置情報が正しく生成され、実行または逆アセンブルが通る | I3 |
| 未参照関数、アドレス非取得の同一関数 2 個、アドレス取得済みの同一関数 2 個 | `--gc-sections` で未参照関数が消え、`--icf safe` で前者のみ統合され後者は別アドレスを保つ | I4 |
| 同一入力に対する 2 回連続のリンク実行 | 出力バイト列がビット単位で一致する | I5 |

## 受けいれ条件

- A1: `src/native/linker/` に純粋 Rust リンカを実装し、[Cargo.toml](../../Cargo.toml) の `[dependencies]` 空制約と WASI ターゲットビルド互換を維持する。
- A2: `tests/full_native_linker_adr0096.rs` に `adr0096_i1_...` から `adr0096_i5_...` を検証する結合テストを実装し、全件成功する。
- A3: `aarch64-apple-darwin` ホスト上で C オブジェクトおよび `-lSystem` と結合した実行ファイルが実機で期待出力を返し、ELF64 各ターゲット出力が `/usr/bin/objdump` の逆アセンブルと再配置検査を通過する。
- A4: `cargo fmt --all -- --check`、`cargo clippy --workspace --locked --all-targets -- -D warnings`、`cargo test --workspace --locked --all-targets`、全 7 ターゲットの `cargo check`、および `adr-guard` がすべて通過する。

## テスト設計

- **TDD 手順**: 実装前に `tests/full_native_linker_adr0096.rs` へ `adr0096_i1_zero_deps_and_single_obj_compat`、`adr0096_i2_multi_obj_and_archive_resolution`、`adr0096_i3_dynamic_got_plt_and_chained_fixups`、`adr0096_i4_gc_sections_and_safe_icf`、および `adr0096_i5_deterministic_link_output` を追加し、未実装による失敗を確認してから各フェーズを実装する。
- **I1 (無依存と既存互換)**: `Cargo.toml` の `[dependencies]` が空であることと、既存の単一モジュール出力が回帰しないことを検証する。
- **I2 と I3 (複数入力解決と動的リンク)**: テスト内で `NativeObject` から複数の `.o` と `.a` を生成して結合し、未参照アーカイブメンバーの除外、未定義シンボルエラー、GOT/Stub/Chained Fixups の構造検証、およびホスト実行での終了コード `0` を確認する。
- **I4 と I5 (GC と ICF、および決定論性)**: 到達不能セクションのサイズ削減、アドレス取得の有無による ICF の出し分け、および 2 回連続リンク結果のバイト一致を検証する。

## トレードオフ

- **純粋 Rust 自前リンカの段階的統合と `linker/` 残置**: 既存の `linker/` (`mimoid-link`) を使えば `mold` の全機能を即座に利用できる一方、WASI 互換やライブラリ組み込み時の無依存制約と衝突する。`src/native/linker/` に最小限の純粋 Rust リンカを統合しつつ `linker/` を検証用として残すことで、無依存性と段階的移行の両立を図る。
- **セーフ ICF の既定採用**: すべての同一関数を統合するアグレッシブ ICF の方がサイズ削減率は高いが、関数ポインタの等価性比較が壊れる危険がある。C や関数型言語のランタイム関数テーブルへの影響を遮断するため、参照種別を検査するセーフ ICF のみを採用する。
- **LTO と汎用リンカスクリプトの除外**: リンカスクリプト一般や LTO プラグインは実装規模に対して `mimoid` の主要用途での費用対効果が低いため、対象外として設計を簡潔に保つ。

## 参考文献

- [ADR 0003: 第 1 級ターゲット 7 環境向けコード生成の順次実装](0003-tier1-build-targets.md)
- [ADR 0010: mold ライブラリ連携用のネイティブ専用リンク境界](0010-mold-native-link-boundary.md)
- [ADR 0017: TailResumptive ハンドラの余剰引数整合、ネイティブ実行権限付与、および Emet ショーケース修復](0017-tail-resumptive-unit-args-and-showcase-alignment.md)
- [ADR 0018: 外部ホストエフェクト境界、決定論的燃料計量、ライブラリ組み込み ABI、および多倍長整数と有理数の接続方針](0018-host-effects-metering-and-embed-abi.md)
- [ロードマップ](../roadmap.md)
- [rui314/mold](https://github.com/rui314/mold)（コミット `84882dcf3a014be860bdbb0bacf01c02477f4825`、`elf/chunks/got.rs`、`elf/chunks/plt.rs`、`elf/gc_sections.rs`、`elf/icf.rs`、`macho/chunks/got.rs`、`macho/chunks/stubs.rs`、`macho/chunks/chained_fixups.rs`、`macho/chunks/code_signature.rs`、`macho/dead_strip.rs`、`macho/icf.rs`）
