# ADR 0138: `mimoid help` コマンドと引数なし起動時の人間向けおよび AI 向け構造化 JSON ヘルプ出力

Status: accepted-pending

## 文脈

現状、`mimoid` CLI（[src/main.rs](../../src/main.rs)）は引数なしで起動するとバージョンのみを標準出力へ返し、サブコマンド一覧やオプション仕様を得るための独立した `help` サブコマンドを持たない。
そのため、人間が利用可能なコマンドを確認する手段が限られ、AI エージェントや自動化スクリプトがサブコマンドの引数とオプション仕様を機械可読な形式で取得する手段も存在しない。

また、`mimoid` の引数解析は外部パーサークレートを使わず手書きで実装されており、`compile` と `link` の `--help` が同一の `print_compile_help` 関数を共有し、`lower-emet` には `--help` 処理自体がない。
そこで本 ADR では、`mimoid help [<SUBCOMMAND>...] [--human | --ai]` を独立したサブコマンドとして導入し、あわせて引数なし起動時の標準出力に人間向けヘルプと `--ai` 案内を出力する仕様を定める。

## 調査した事項

`.worktrees/proposal-adrs` のコードベースを調査し、以下の事実を確認した。

- [src/main.rs](../../src/main.rs#L95-L108) の `main` 関数は、`args.len() <= 1`（引数なし）のとき `println!("mimoid {}", mimoid::version())` を標準出力へ出して終了コード `0` で終了する。続く `match args[1].as_str()` は `"compile"`、`"link"`、`"lower-emet"` の 3 つだけを分岐し、`"help"`、`"--help"`、`"-h"`、`"--version"` はすべて `_` ブランチから `print_usage_and_exit()` へ落ちる。
- [src/main.rs](../../src/main.rs#L88-L93) の `print_usage_and_exit()` は、3 サブコマンドの 1 行要約を標準エラー出力へ出して `process::exit(2)` で終了する。
- [src/main.rs](../../src/main.rs#L72-L86) の `print_compile_help()` は `compile` のリンカオプションのみを標準出力へ出して `process::exit(0)` で終了し、`run_compile`（[src/main.rs](../../src/main.rs#L454)）と `run_link`（[src/main.rs](../../src/main.rs#L261)）の双方から `--help` / `-h` で呼ばれている。一方、`run_lower_emet`（[src/main.rs](../../src/main.rs#L142-L210)）には `--help` / `-h` の分岐がない。
- [Cargo.toml](../../Cargo.toml#L28-L31) の `[dependencies]` には `serde` および `serde_json` が含まれていない。また、[src/json.rs](../../src/json.rs#L3-L80) には `JsonValue` 列挙型と `parse_json` パーサーが実装されているが、JSON 文字列へのシリアライズ関数は実装されていない。
- `tests/` 配下の既存結合テストに、`mimoid` バイナリを引数なしで起動してバージョン表示を検証するテストは存在しない。

## 実装すること

### 1. 独立した `help` サブコマンドと `--version` の追加

[src/main.rs](../../src/main.rs) のサブコマンド分岐に `"help"` を追加し、`mimoid help [<SUBCOMMAND>...] [--human | --ai]` の構文を受け付ける。
`--human` と `--ai` は排他オプションとし、同時指定時は標準エラー出力へエラーを出して終了コード `2` で終了する。

`--human` と `--ai` のいずれも指定しない場合は、`--human` が指定されたものとして扱う。
また、引数なし起動時のバージョン表示をヘルプ表示へ変更することに伴い、`--version` および `-V` で `mimoid <version>` を標準出力へ出して終了コード `0` で終了する経路を追加する。

### 2. サブコマンドメタデータ表とパス解決

`mimoid` のコマンド木（ルート `mimoid`、およびサブコマンド `compile`、`link`、`lower-emet`、`help`）を静的メタデータ構造として一元定義し、人間向けヘルプ生成と `--ai` JSON 生成の双方で同じ定義を参照する。
`<SUBCOMMAND>...` が空の場合はルート `mimoid` を対象とし、非空の場合は先頭から順にサブコマンド名を解決する。

指定されたサブコマンドパスに存在しないコマンド名が含まれる場合（または 2 段目以降に非存在名を指定した場合）は、`--human` と `--ai` のいずれであっても標準出力へ何も出力せず、不明なサブコマンド名とパスを含むエラーメッセージを標準エラー出力へ出して終了コード `2` で終了する。

### 3. 人間向けヘルプ、引数なし起動、および `--ai` JSON 出力

`--human` 時および引数なし起動（`mimoid`）時は、対象コマンドの人間向けヘルプテキストを標準出力へ出して終了コード `0` で終了する。
ルートヘルプ（`mimoid` 引数なし、`mimoid help`、`mimoid help --human`、`mimoid --help`、`mimoid -h`）の末尾には、`AI Help:` 節として `mimoid help [<SUBCOMMAND>...] --ai` の利用案内を含める。

既存の `mimoid <subcommand> --help` / `-h` は後方互換のため維持し、各サブコマンド（`compile`、`link`、`lower-emet`、`help`）自身の人間向けヘルプを標準出力へ出して終了コード `0` で終了するように揃える。

`--ai` 時は、[voxid ADR 0055](https://github.com/tett23/voxid/blob/main/docs/adr/0055-cli-help-human-and-ai-json.md) に準拠した単一の JSON オブジェクト（`schema_version: "1"`、`command`、`path`、`about`、`usage`、`args`、`options`、`subcommands`、`examples`）を標準出力へ出力して終了コード `0` で終了する。
JSON の直列化は [src/json.rs](../../src/json.rs) へシリアライズ機能を追加するか `JsonValue` 経由で行い、外部クレート依存を増やさない。

## 実装しないこと

- `compile`、`link`、`lower-emet` 等の通常実行コマンドへ `--ai` 出力オプションを一括導入すること。
- 既存の `mimoid <subcommand> --help` / `-h` の出力形式を JSON へ置き換えること（後方互換のため人間向けテキストを維持する）。
- 外部配布用の独立した JSON Schema ファイルの自動生成。

## 型とデータ構造

[src/main.rs](../../src/main.rs)（または新設する `help` モジュール）に定義するコマンドメタデータおよび AI 向け JSON 出力構造を以下に示す。

```rust
struct HelpAiDocument {
    schema_version: &'static str, // "1"
    command: String,
    path: Vec<String>,
    about: Option<String>,
    usage: String,
    args: Vec<HelpAiArg>,
    options: Vec<HelpAiOption>,
    subcommands: Vec<HelpAiSubcommand>,
    examples: Vec<String>,
}

struct HelpAiArg {
    name: String,
    value_name: Option<String>,
    required: bool,
    multiple: bool,
    help: Option<String>,
    possible_values: Vec<String>,
}

struct HelpAiOption {
    long: Option<String>,
    short: Option<String>,
    value_name: Option<String>,
    required: bool,
    takes_value: bool,
    help: Option<String>,
    possible_values: Vec<String>,
    env: Option<String>,
}

struct HelpAiSubcommand {
    name: String,
    about: Option<String>,
}
```

## CLI の呼び出しとヘルプ

呼び出し構文は `mimoid help [<SUBCOMMAND>...] [--human | --ai]` とする。
主な実行例は以下のとおりである。

- `mimoid`（引数なし起動: ルート `mimoid` の人間向けヘルプと `AI Help:` 案内を標準出力へ出力、終了コード `0`）
- `mimoid help`（同上）
- `mimoid help --human`（同上）
- `mimoid help --ai`（ルート `mimoid` の構造化 JSON ヘルプを標準出力へ出力、終了コード `0`）
- `mimoid help compile --ai`（`compile` サブコマンドの構造化 JSON ヘルプ）
- `mimoid --help` / `mimoid compile --help`（後方互換の人間向けヘルプ、終了コード `0`）

`mimoid` 引数なしおよび `mimoid help` の標準出力イメージを以下に示す。

```text
mimoid — A compiler backend specialized for functional programming languages

Usage: mimoid <COMMAND> [OPTIONS]

Commands:
  compile     Compile MCore IR, AST, or Emet source to native/WASM output
  link        Link multiple .mcor modules into one .mcor archive
  lower-emet  Lower Emet AST/CBOR into MCore IR
  help        Show human-readable or AI-structured help for mimoid commands

Options:
  -h, --help     Print help
  -V, --version  Print version

AI Help:
  Run `mimoid help [<SUBCOMMAND>...] --ai` for machine-readable JSON help.
```

`mimoid help compile --ai` の標準出力 JSON イメージを以下に示す。

```json
{
  "schema_version": "1",
  "command": "compile",
  "path": ["mimoid", "compile"],
  "about": "Compile MCore IR, AST, or Emet source to native/WASM output",
  "usage": "mimoid compile <input|-> -o <out> [OPTIONS]",
  "args": [
    {
      "name": "input",
      "value_name": "INPUT",
      "required": true,
      "multiple": false,
      "help": "Input file path or '-' for stdin",
      "possible_values": []
    }
  ],
  "options": [
    {
      "long": null,
      "short": "o",
      "value_name": "OUT",
      "required": true,
      "takes_value": true,
      "help": "Output file path",
      "possible_values": [],
      "env": null
    }
  ],
  "subcommands": [],
  "examples": [
    "mimoid compile input.mcor -o out.exe"
  ]
}
```

## 不変条件

- `I1`: `mimoid help` は `--human` と `--ai` の同時指定を排他エラーとして標準エラー出力で拒否し（非ゼロ終了コード）、どちらも指定しない場合は `--human` 指定時と同一の人間向けヘルプを標準出力へ出力して終了コード `0` で終了する。
- `I2`: `mimoid`（引数なし）は、終了コード `0` で人間向けヘルプを標準出力へ出力し（標準エラー出力は空）、その末尾に `AI Help:` 節と `--ai` の案内文字列（`mimoid help [<SUBCOMMAND>...] --ai`）を含む。
- `I3`: `mimoid help [<SUBCOMMAND>...] --ai` は、存在する任意のコマンドパスに対して `schema_version`（`"1"`）、`command`、`path`、`about`、`usage`、`args`、`options`、`subcommands`、`examples` を含む単一の有効な JSON オブジェクトのみを標準出力へ出力して終了コード `0` で終了する。
- `I4`: `mimoid help <SUBCOMMAND>...` に存在しないサブコマンド名が含まれる場合、`--human` と `--ai` のいずれを指定しても標準出力へ何も出力せず、標準エラー出力へエラーを出力して非ゼロ終了コードで終了する。
- `I5`: `mimoid --help`、`mimoid -h`、`mimoid compile --help`、`mimoid link --help`、`mimoid lower-emet --help` は、いずれも人間向けヘルプを標準出力へ出して終了コード `0` で終了する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `mimoid`（引数なし） | ルートの人間向けヘルプと `AI Help:` 案内を標準出力へ出し、終了コード `0` | `I2` |
| `mimoid help` | `--human` と同一のルート人間向けヘルプを標準出力へ出し、終了コード `0` | `I1` |
| `mimoid help --human --ai` | 排他エラーを標準エラーへ出し、非ゼロ終了コード | `I1` |
| `mimoid help --ai` | `path: ["mimoid"]` かつ `subcommands` に全コマンドを含む有効な JSON を出力し、終了コード `0` | `I3` |
| `mimoid help compile --ai` | `path: ["mimoid", "compile"]` かつ `args`、`options`、および `examples` を含む有効な JSON を出力し、終了コード `0` | `I3` |
| `mimoid help unknown-cmd --ai` | 標準出力は空、標準エラーへエラーを出力し、非ゼロ終了コード | `I4` |
| `mimoid help compile extra --ai` | 2 段目が存在しないため標準出力は空、標準エラーへエラーを出力し、非ゼロ終了コード | `I4` |
| `mimoid compile --help` | `compile` の人間向けヘルプを標準出力へ出し、終了コード `0` | `I5` |

## 受けいれ条件

- `A1`: `cargo test` で、`mimoid` 引数なし起動、`mimoid help` の `--human` 既定動作、`--human --ai` 排他、`--ai` 構造化 JSON 出力、不明サブコマンド時の非ゼロ終了、および既存 `--help` 互換を検証する結合テストがすべてパスする。

## テスト設計

`tests/` に CLI ヘルプ仕様を検証する結合テストを追加する。

- `adr0138_i1_help_defaults_to_human_and_rejects_conflicting_flags`: `mimoid help` が `mimoid help --human` と同一の標準出力を返すこと、および `mimoid help --human --ai` が標準出力空かつ非ゼロ終了コードになることを検証する。
- `adr0138_i2_no_args_outputs_human_help_with_ai_guidance`: 引数なしの `mimoid` が終了コード `0`、標準エラー空で標準出力へ人間向けヘルプと `AI Help:` 案内を出力することを検証する。
- `adr0138_i3_help_ai_outputs_valid_json_for_root_and_subcommands`: `mimoid help --ai`、`mimoid help compile --ai`、`mimoid help link --ai`、`mimoid help lower-emet --ai` の標準出力を `mimoid::json::parse_json` でパースし、`schema_version == "1"` と必須全 9 フィールドが存在することを検証する。
- `adr0138_i4_help_unknown_subcommand_fails_with_nonzero_exit`: `mimoid help unknown-cmd`、`mimoid help unknown-cmd --ai`、`mimoid help compile extra --ai` で標準出力が空、標準エラー非空、非ゼロ終了コードになることを検証する。
- `adr0138_i5_a1_legacy_help_flags_remain_human_readable`: `mimoid --help`、`mimoid -h`、`mimoid compile --help`、`mimoid link --help`、`mimoid lower-emet --help` が終了コード `0` で人間向けヘルプを標準出力へ返すことを検証する。

## トレードオフ

引数なし起動をバージョン表示から人間向けヘルプへ変更することで、従来の `mimoid`（引数なし）に依存していたスクリプトには影響が生じる可能性がある。
しかし、既存テストに引数なしバージョン表示の依存はなく、`--version` / `-V` を明示オプションとして設けることでバージョン取得の代替経路を確保できる。

また、`serde_json` を追加せず [src/json.rs](../../src/json.rs) を利用する方式は、ビルド依存とバイナリサイズを増やさない利点がある一方、フィールド定義とシリアライズ記述を手動で揃える必要がある。
これはユニットテストで必須フィールドとエスケープの検証を行うことで担保する。

## 参考文献

- [voxid ADR 0055: `voxid help` コマンドによる人間向け・AI 向け構造化 JSON ヘルプ出力](https://github.com/tett23/voxid/blob/main/docs/adr/0055-cli-help-human-and-ai-json.md)
