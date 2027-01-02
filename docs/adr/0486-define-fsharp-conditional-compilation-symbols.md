# ADR 0486: F# の条件付きコンパイル指令と定義シンボルオプションを処理する

Status: proposed

## 文脈

F# のソースコードは、ターゲット環境やビルド構成に応じてコードを出し分けるため、`#if`、`#elif`、`#else`、および `#endif` による条件付きコンパイル指令を使う。
しかし現在の `mimoid-fsharp`（`origin/main` コミット `664fd64d`）は、これらの指令を前処理で評価せず、文法上の空白（トリビア）として読み飛ばしている。

その結果、真の分岐と偽の分岐の両方が構文解析と下ろしへ渡り、両方の分岐に同名の定義があるプログラムが失敗する。
実際、最小再現プログラム `min/f24_ifdef2.fs`（`#if FOO` 側で `let f () = 1`、`#else` 側で `let f () = 2` を定義）を実行すると、`mimoid-fsharp` は `fsharp: module link error: conflicting function definition 'M__f' during module link` で停止する。

一方、参照実装 `mimoid-ref-dotnet:local`（.NET `10.0.405` の `fsc.dll`）では、`FOO` 未定義時は `2`、`-d:FOO` または `--define:FOO` 指定時は `1` を出力する。
本 ADR は、`mimoid-fsharp` に F# 準拠の条件付きコンパイル前処理とシンボル定義オプション `-d` / `--define` を導入し、定義済みシンボル、演算子、およびエラー条件の境界を定める。

## 調査した事項

### 現在の F# フロントエンドの挙動

`origin/main`（`664fd64d`）でビルドした `./languages/fsharp/target/debug/mimoid-fsharp` に `/tmp/mimoid-min-extract/min/f24_ifdef2.fs -o /tmp/f24_repro` を渡すと、終了コード `1` で `fsharp: module link error: conflicting function definition 'M__f' during module link` となった。
同じ入力へ `--dump-cst` を付けて実行すると、`#if FOO` 側の `let f () = 1` と `#else` 側の `let f () = 2` の両方が `ModuleDeclsAt` 内の `ModuleDecl` として出力された。

文法ファイル `languages/fsharp/grammar/FSharp.hpeg:25,29,740,755-759` は、`Directive` を `%trivia Directive` と `Sp` に含め、`# #if, #else and #endif lines are read as spaces, and all branches are parsed` のコメントどおり `#if`、`#else`、`#endif` 行を空白として捨てている。
また `DirectiveName`（`FSharp.hpeg:758`）には `'elif'` が含まれていないため、`#elif` を含むファイルは `HashDirective`（`88` 行）などとして誤って解釈されるか構文エラーになる。

下ろし側の `languages/fsharp/src/lower.rs:83,155-164,765-767` の `parse` は、`FSHARP_TRIVIA` を渡して `grammar()?.parse_cst(source, FSHARP_TRIVIA)` を直接呼ぶだけであり、前処理の段階を持たない。
CLI エントリポイントの `languages/fsharp/src/main.rs:5-14` は空の `LanguageFlags` を使う `run_program_compiler_cli_with_exports`（`languages/common/src/cli.rs:841-857`）を呼んでおり、`mimoid-fsharp --help` にもコンパイル時シンボルを定義するオプションが存在しない。

### 参照実装 `fsc.dll` の挙動確認

`mimoid-ref-dotnet:local` 内の `/usr/share/dotnet/sdk/10.0.405/FSharp/fsc.dll` を直接実行し、単体コンパイラの既定シンボル、オプション構文、式規則、およびエラー条件を確かめた。

- `fsc.dll --help` は `--define:<string>`（短縮形 `-d`）を示し、実測では `-d:FOO`、`--define:FOO`、および `-d FOO` のいずれも `FOO` を定義した一方、`"-d:A;B"` と `"-d:A,B"` は分割されず `A` を定義しなかった。
- 既定の定義済みシンボルを調べたところ、`COMPILED` は `true`、`INTERACTIVE`、`DEBUG`、`TRACE`、`NET`、`NETCOREAPP`、`FSHARP`、`true`、および `false` はすべて `false` であり、`#if true` も定義済みシンボル `true` の有無として評価された。
- `#if` と `#else` は論理演算子 `!`、`&&`、`||`、括弧 `(...)`（`A || B && C` で `A=true, B=false, C=false` のとき真となる優先順位 `!` > `&&` > `||`）、および行末の `//` コメントを受け付けた。
- `#elif` は F# `10.0` 既定では `error FS3350`（F# `11.0` 機能）となるが、`--langversion:preview` を指定すると期待どおり評価された。
- 有効分岐内の文字列リテラル（`"..."`）や入れ子ブロックコメント（`(* ... *)`）に書かれた `#if` は指令として扱われなかった一方、無効分岐内では文字列やブロックコメントの中身を字句解析せず行単位の `#if` / `#else` / `#endif` ネスティングだけを数えた。
- 閉じられていない `#if` は `error FS0513`、対応する `#if` の無い `#endif` は `error FS0010`、不完全な条件式 `#if A &&` は `error FS3184` でエラー終了した。

## 実装すること

### 1. F# 条件付きコンパイル前処理器

`languages/fsharp/src/preproc.rs`（または `lower.rs` 配下の前処理モジュール）を新設し、`FSharp.hpeg` による構文解析の前段でソース文字列を受け取る `preprocess_source(source: &str, defines: &BTreeSet<String>) -> Result<String, String>` を実装する。

指令の認識と分岐スキップは、確認した F# の字句規則に従って次の手順で行う。

- 有効分岐の走査中は通常文字列 `"..."`（`\\` と `\"` を考慮）、逐語文字列 `@"..."`（`""` を考慮）、三重引用符文字列 `"""..."""`、文字リテラル `'\''` / `'"'`、行コメント `//...`、および入れ子のブロックコメント `(* ... *)` を追跡し、これらの内部に現れる `#` 行を指令とみなさない。
- 上記の文字列とコメントの外にある行頭（`[ \t]*` の直後）で `#` に続いて `if`、`elif`、`else`、または `endif`（直後が識別子文字 `[A-Za-z0-9_]` でないもの）が現れた行だけを条件付きコンパイル指令として処理する。
- 無効分岐の走査中は文字列やブロックコメントの区切りを追跡せず、行頭の `#if` / `#elif` / `#else` / `#endif` によるスタック深度だけを追跡し、内側の無効分岐にある `#if` 条件式は評価しない。
- 指令行そのもの、および無効分岐に含まれるすべての行は、元の改行（`\n` または `\r\n`）だけを保った空行へ置き換え、後続行の行番号と列位置を変えない。

これにより `FSharp.hpeg` へ渡るテキストから無効分岐と条件指令が消えるため、`FSharp.hpeg:755-758` の `DirectiveName` から `'if' / 'else' / 'endif'` を取り除き、`#nowarn`、`#warnon`、`#line`、および行番号指令 `[0-9]` だけを残す。
ファイル先頭や構文外の `#nowarn` や `#line`、および `#r` 等の `HashDirective` の既存扱いは変えない。

### 2. 定義済みシンボルと条件式の評価

既定で定義されるシンボル集合は `COMPILED` の 1 つだけとし、`DEBUG`、`TRACE`、`NET`、`NETCOREAPP`、`INTERACTIVE`、`FSHARP`、および `true` / `false` は既定では定義しない。
これは単体コンパイラ `fsc.dll` の既定挙動と一致する。

条件式は `#if <expr>` および `#elif <expr>` の後ろ（行末の `// ...` コメントを除く）で次の再帰下降構文を受け付ける。

- `Expr := OrExpr`
- `OrExpr := AndExpr ('||' AndExpr)*`
- `AndExpr := NotExpr ('&&' NotExpr)*`
- `NotExpr := '!' NotExpr | Primary`
- `Primary := Ident | '(' OrExpr ')'`

識別子 `Ident`（`[A-Za-z_][A-Za-z0-9_]*`）は、既定シンボル `COMPILED` または利用者が与えた定義集合に含まれるとき `true`、含まれないとき `false` と評価する（`true` と `false` もリテラル定数ではなく一般の識別子として扱う）。
`#elif` は F# `11` 相当として既定の言語設定でも受理し、`#if` と同じ式構文と分岐規則（先行分岐が真になった後は後続の `#elif` と `#else` を無効にする）で評価する。

### 3. 不正指令の診断とエラー処理

次の不正な指令と式は、黙って読み飛ばさず `<行>:<列>: ...` の位置付きエラーで拒否する。

- 閉じられていない `#if` がファイル末尾（EOF）まで残った場合。
- 対応する `#if` が無い `#elif`、`#else`、または `#endif` が出現した場合。
- 同じ `#if` ブロック内で `#else` より後に `#elif` または別の `#else` が出現した場合（外側の無効分岐内を含む）。
- 有効な分岐または同一段の分岐切り替えで `#if` / `#elif` の条件式が空、括弧が不釣り合い、演算子の被演算子が欠落、あるいは `//` コメント以外の余分なトークンが末尾に残った場合。
- `#else` や `#endif` の後ろに `[ \t]` と `// ...` コメント以外の余分な文字が残った場合。

### 4. CLI オプション `-d` / `--define` とライブラリ API

`languages/fsharp/src/lower.rs`（または `options` モジュール）に `pub struct FSharpCompileOptions { pub defines: BTreeSet<String> }` を定義し、全ソースと `--dump-cst` の双方に前処理を適用する `compile_program_with_options` を用意する。
`languages/fsharp/src/main.rs` は `run_program_compiler_cli_with_exports` から `run_program_compiler_cli_with_flags`（`languages/common/src/cli.rs:900-915`）へ切り替え、`LanguageFlags<FSharpCompileOptions>` を渡す。

CLI フラグは次の 4 形式を繰り返し指定可能として受理し、値として与えたシンボル名を `options.defines` へ追加する。

- `-d:<symbol>` および `--define:<symbol>`
- `-d <symbol>` および `--define <symbol>`

空のシンボル名（`-d:`、`--define:`）、引数欠落（末尾の `-d` または `--define`）、および `;` や `,` や空白を含む不正な識別子（`[A-Za-z_][A-Za-z0-9_]*` に一致しない文字列）は、`languages/haskell/src/main.rs:110-115` の `-D` 検査と同様に CLI エラー（終了コード `1`）で拒否する。
埋め込み標準ライブラリ `FSharpCore.fs`（[ADR 0079](0079-fsharp-core-stdlib-and-dotnet-boundary.md)）のコンパイルには利用者の `-d` 指定を持ち込まず、既定シンボル集合（`COMPILED` のみ）を使う。

ライブラリ API の `FRONTEND.parse`（`languages/fsharp/src/lower.rs:155-164,765-767`）も既定シンボル（`COMPILED` のみ）で `preprocess_source` を通す。
前処理済みのソースから `#if` / `#elif` / `#else` / `#endif` 行は既に空行へ置換されているため、CLI から事前前処理したソースを `compile_program(&FRONTEND, ...)` へ渡しても二重適用による変化は起きず、既存のテスト呼び出し側も特別なオプション無しで `f24_ifdef2.fs` 相当のプログラムを処理できる。

## 実装しないこと

- MSBuild の `.fsproj` 解析や `<DefineConstants>` の `;` 区切り文字列の自動読み込み（CLI 呼び出し側が必要なシンボルを `-d` ごとに展開して渡す）。
- ソースファイル単位で異なる `-d` シンボル集合を切り替えるオプション（プログラム全体の入力 `.fs` と `.fsi` へ同一の集合を適用する）。
- `#define` や `#undef` のような F# に存在しない C プリプロセッサ指令、および整数比較式（`A == 1` など）。
- テキスト中の `#if` 指令を構文木（CST）ノードとして保持すること。

## 型とデータ構造

`languages/fsharp/src/lower.rs`（または `preproc.rs`）に追加する公開型は次のとおりである。

```rust
// languages/fsharp/src/preproc.rs
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FSharpCompileOptions {
    /// Conditional compilation symbols passed via `-d` / `--define` (ADR 0486).
    pub defines: std::collections::BTreeSet<String>,
}

/// Evaluate `#if` / `#elif` / `#else` / `#endif` with `COMPILED` plus `defines`, preserving line numbers.
pub fn preprocess_source(
    source: &str,
    defines: &std::collections::BTreeSet<String>,
) -> Result<String, String>;
```

内部状態としては、`IfFrame { parent_active: bool, cur_active: bool, any_taken: bool, seen_else: bool, open_line: usize }` のスタック（[ADR 0068](0068-haskell-cpp-and-library-syntax.md) と同様の構造）を用いる。

## CLI の呼び出しとヘルプ

`mimoid-fsharp` で `-d` と `--define` を指定する呼び出し例は次のとおりである。

```console
$ mimoid-fsharp main.fs -o out --emit exe
$ mimoid-fsharp -d:FOO main.fs -o out --emit mcor
$ mimoid-fsharp --define:FOO -d BAR main.fs --dump-cst
```

`languages/fsharp/src/main.rs` の `FLAGS_HELP` には、`languages/common/src/cli.rs:1163-1173` のインデントと桁合わせに揃えて次の 2 行を設定する。

```text
  -d:<symbol>, --define:<symbol>        define a conditional compilation symbol (repeatable;
                                        also accepts -d <symbol> and --define <symbol>)
```

## 不変条件

- `I1`: `#if` / `#elif` / `#else` / `#endif` で偽となった分岐のコードは前処理で空行へ置換されて構文解析に渡らず、真となった分岐の定義だけが出力プログラムに含まれる。
- `I2`: オプション未指定時は `COMPILED` だけが真と評価され、`DEBUG`、`TRACE`、`NET`、`NETCOREAPP`、`INTERACTIVE`、`FSHARP`、`true`、および `false` を含む未定義シンボルはすべて偽と評価される。
- `I3`: `-d:<symbol>`、`--define:<symbol>`、`-d <symbol>`、`--define <symbol>` で指定したシンボルは `;` や `,` で暗黙分割されずに定義集合へ追加され、式評価では演算子優先順位 `!` > `&&` > `||` と括弧 `(...)` に従う。
- `I4`: 入れ子の `#if`、行末の `//` コメント付き指令、および有効分岐内の文字列リテラルと `(* ... *)` ブロックコメント中の `#` 行を誤って指令と解釈せず、全分岐を通じた後続行の行番号を元のソースと一致させる。
- `I5`: 閉じられていない `#if`、対応の無い `#elif` / `#else` / `#endif`、`#else` 後の `#elif` / `#else`、構文不正な条件式、および空または不正な識別子の `-d` / `--define` 指定は、すべて非 0 終了のエラーとして拒否される。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `min/f24_ifdef2.fs`（フラグなし） | `2` を出力（リンク重複エラーにならない） | `I1`, `I2` |
| `min/f24_ifdef2.fs` に `-d:FOO`、`--define:FOO`、`-d FOO`、または `--define FOO` | すべて `1` を出力 | `I1`, `I3` |
| `#if COMPILED` と `#if !DEBUG && !true` を含むプログラム（フラグなし） | 両方の真分岐が選ばれる | `I2` |
| `-d:A` のみ指定して `#if A \|\| B && C` と `#if !A ... #elif A ... #else ... #endif` | 前者は真、後者は `#elif A` の分岐を選択 | `I3` |
| 文字列 `"...\n#if X\n..."`、ブロックコメント `(* #if Y *)`、および行末コメント `#if A // note` に続けて入れ子 `#if` を置き、後続行で構文エラーまたは位置確認を行う | 文字列とコメント内は無視され、行番号が元ファイルと一致する | `I4` |
| 未閉鎖 `#if`、孤立 `#endif`、`#else` 後の `#elif B`、`#if A &&`、および `-d:` / `-d:A;B` | すべてコンパイルエラーまたは CLI エラーで非 0 終了 | `I5` |

## 受けいれ条件

- `A1`: 境界の表の各入力に対するテストがネイティブと Wasm の両方で通る。
- `A2`: `mimoid-fsharp --help` に `-d:<symbol>, --define:<symbol>` が表示され、`--dump-cst` でも `-d` の結果が反映される。
- `A3`: `languages/fsharp` の既存テスト（`#nowarn` を含む `e2e.rs` など）、Clippy（`-D warnings`）、および `cargo fmt --check` がすべて通る。

## テスト設計

`languages/fsharp/tests/adr0486.rs` を作成し、前処理単体、ライブラリ API、および CLI バイナリ実行のテストを追加する。

- `adr0486_i1_i2_ifdef_default_symbols_and_f24`: `min/f24_ifdef2.fs` 相当のプログラムがフラグ無しで `2` を出力し、`COMPILED` が真、`DEBUG` や `true` などが偽となることをネイティブと Wasm で検証する。
- `adr0486_i1_i3_cli_define_flags_and_boolean_ops`: `mimoid-fsharp` バイナリへ `-d:FOO`、`--define:FOO`、`-d FOO`、`--define FOO`、および複数 `-d` を渡して `1` 出力、`!`/`&&`/`||`/括弧の優先順位、および `#elif` を検証する。
- `adr0486_i4_nested_comments_strings_and_line_numbers`: 入れ子の `#if`、行末 `//` コメント、文字列とブロックコメント内の `#if` 無視、および後続エラー報告の行番号保存を検証する。
- `adr0486_i5_malformed_directives_and_bad_flags`: 未閉鎖 `#if`、孤立 `#endif`、`#else` 後の `#elif`、不正条件式、`"-d:A;B"`、および引数欠落 `-d` が非 0 エラーになることを検証する。
- `adr0486_a2_cli_help_and_dump_cst`: `--help` の出力と `-d:FOO --dump-cst` での分岐選択を検証する。

## トレードオフ

`.hpeg` 文法（`FSharp.hpeg`）で条件付きコンパイルを処理せず、独立した字句スキャン型の前処理パスとして先に評価する方式は、`Peg-hs` 構文木がネストした `#if` 状態やオフサイドルールを扱う複雑さを避けられ、無効分岐の構文未対応構文（例：F# の他プラットフォーム向け固有構文）によってパースが止まる問題も防げる。
一方で、`FSharp.hpeg` 文法の単体テストだけでは `#if` を処理しないため、`FRONTEND.parse` と `mimoid-fsharp --dump-cst` の双方にこの前処理を必ず通す設計で整合を保つ。

また、CLI フラグとして `;` 区切りの `-d:A;B` を暗黙分割せず `fsc.dll` と同じ単一シンボル単位の繰り返し指定（およびスペース区切り互換の `-d A` / `--define A`）だけを許す判断は、MSBuild 依存を持ち込まず `fsc.dll` の仕様と完全に揃えられる一方、`.fsproj` 連携側では定数ごとのフラグ分割が必要になる。

## 参考文献

- [ADR 0068: Haskell の CPP 前処理とライブラリ構文](0068-haskell-cpp-and-library-syntax.md)
- [ADR 0079: F# の標準ライブラリ FSharp.Core と .NET 境界](0079-fsharp-core-stdlib-and-dotnet-boundary.md)
- [ADR 0189: Haskell の拡張の指定をファイルの外からも受け取り、対応しない拡張を黙って無視しない](0189-tell-the-haskell-frontend-which-extensions-are-on.md)
- [ADR 0468: mimoid-hs にソース探索パス指定 -i を追加する](0468-add-haskell-include-search-path-flag.md)
- F# Language Specification, "Lexical Analysis: Conditional Compilation" および .NET SDK 10.0.405 `fsc.dll --help`
- 調べた版: `tett23/mimoid` `origin/main`（`664fd64d`）の `languages/fsharp/grammar/FSharp.hpeg:25,29,88,740,746-759`、`languages/fsharp/src/lower.rs:83,149-164,765-767`、`languages/fsharp/src/main.rs:5-14`、`languages/common/src/cli.rs:841-915,1163-1198`、`languages/haskell/src/main.rs:10-19,108-120,155-181`、`min/f24_ifdef2.fs`、および Docker イメージ `mimoid-ref-dotnet:local`
