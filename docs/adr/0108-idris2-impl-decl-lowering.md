# ADR 0108: Idris 2 の `ImplDecl` ローワリング拡張と `strict` 失敗の解消

Status: accepted-pending

## 文脈

[6 言語と Emet の標準ライブラリコンパイル調査](../research/2026-12-17-six-languages-and-emet-stdlib-survey.md)では、Idris 2 標準ライブラリ（`Idris2/libs/{prelude,base}/**/*.idr`、全 150 ファイル）の単体コンパイルで 23 件が通過し、127 件が失敗した。失敗のうち 54 件は `unsupported declaration ImplDecl` であり、単一要因として最大の障壁になっている。

この失敗は構文解析の欠如ではなく、型テーブル構築時の `ImplDecl` 読み取りが `None` を返した際に `strict` モードが即座にエラーを送出する設計に起因する。本 ADR は、未登録インターフェース、`using` 節、および制約解決不能時の `ImplDecl` の扱いを定め、54 件の `unsupported declaration ImplDecl` 失敗を解消する。

## 調査した事項

[Idris2.hpeg](../../languages/idris2/grammar/Idris2.hpeg)、[tables.rs](../../languages/idris2/src/lower/tables.rs)、[check.rs](../../languages/idris2/src/lower/check.rs)、[classes.rs](../../languages/idris2/src/lower/classes.rs)、[lower.rs](../../languages/idris2/src/lower.rs)、および [e2e.rs](../../languages/idris2/tests/e2e.rs) を直接確認した。

まず構文定義では、`Idris2.hpeg:259-271` において `ImplDecl` が `ImplBody` を持ち、`ImplBody` は任意の `[Name]`、暗黙束縛 `ImplBinds`、制約列 `Constraints`、インターフェース `Name`、型頭部の `SimpleExpr` 列、任意の `using Name+` 節、および `where` ブロックを受理する。また `Constraints` は単一の `AppExpr` だけでなく `(Name : TypeExpr)` 形式の束縛制約も許容する。

しかし、`tables.rs:1588-1613` の `read_impl_decl` は、次の 3 つのいずれかに該当すると `None` を返す。第一に `ImplBody` がトークン `using` を含む場合（`1596-1598` 行）、無条件で `None` を返す。第二に `lookup_iface` が実装対象インターフェースを見つけられない場合（`1599` 行）、`None` を返す。第三に `h.context` のいずれかの制約で `read_constraint`（`2181-2192` 行）が `None` を返す場合、`collect::<Option<Vec<_>>>()?`（`1601-1605` 行）により全体が `None` になる。

さらに、`tables.rs:1008-1015` の `build_tables` は `read_impl_decl` が `None` を返したとき、`strict` が `true`（`lower.rs:850` の `lower_program` から渡される）であれば `Err(unsupported_declaration(idecl))` を返す。一方で、`lower.rs:3815` の `check_top_decl` は `"ImplDecl" => Ok(())` と分類しており、`check.rs:624-629` の `tc_impl` および `classes.rs:881-886` の `lower_impl_decl` も、`t.instances` や `t.ifaces` に該当項目が無ければ `Ok(())` を返してスキップする実装になっている。

なお制約の読み取りについて、`tables.rs:2257-2291` の `read_constraints_expr_bound`（関数型宣言向け）は `BracketedExpr` と `Tuple` による複数制約を展開し、解決できない制約は `filter_map` で除外する。これに対し `read_impl_decl` が呼ぶ `read_constraint`（`tables.rs:2181-2192`）は `SimpleExpr -> Name` の単一形式しか読めず、タプル制約 `(Eq a, Show b) =>` や未登録インターフェースの制約で即座に `None` を返す。

既存のテストでは、`e2e.rs:265-273` の `adr0051_i1_implementation_is_reported` が `implementation Show D using foo where ...` に対して `3:1: unsupported declaration ImplDecl` を期待している。

## 実装すること

### 1. `using` 節のサポート

`tables.rs:871-877` の `ImplHeader` に `using` 節で指定された名前付き実装を保持するフィールドを追加し、`impl_header`（`tables.rs:879-902`）で `Kw<'using'>` の直後にある `Name` 列を抽出する。あわせて `read_impl_decl`（`tables.rs:1596-1598`）の `has_token("using")` による早期 `return None` を削除する。

型検査では、`check.rs:638-652` の `tc_impl` が親インターフェースの辞書を解決する `Pending::Supers` に `using_names` を引き渡す。親インターフェースの各制約を解決する際、`using_names` に指定された名前付き実装（`resolve_named`）の中から制約に適合する候補を優先して選び、該当が無ければ通常の無名解決（`resolve_in`）へフォールバックする。

### 2. 未登録インターフェースの非エラー化

`read_impl_decl` の戻り値を「構文・ヘッダ欠損（`Malformed`）」と「対象インターフェース未登録によりスキップ（`Skipped`）」および「登録成功（`Instance`）」を区別できる型（または `Result<Option<Instance>, ()>`）に改める。`impl_header(idecl)` が `None` の場合のみ `strict` モードで `unsupported_declaration(idecl)` を返し、対象インターフェースが `lookup_iface` で見つからない場合は `Skipped` として `t.instances` への追加だけを省く。

このとき `impl_index` の加算（`tables.rs:1010, 1301`、`check.rs:602`、`lower.rs:889`）は維持し、後続の `ImplDecl` とシンボル番号の対応を崩さない。`tc_impl`（`check.rs:624-629`）と `lower_impl_decl`（`classes.rs:881-886`）は既存のとおり `t.instances` 不在時に `Ok(())` でスキップする。

### 3. 制約解決時のタプル展開と部分フォールバック

`read_impl_decl` の `context` 読み取り（`tables.rs:1601-1605`）では、`read_constraint` を直接 `?` で集約する代わりに、関数型と同じく `BracketedExpr` / `Tuple` の展開を伴う制約リスト読み取りを適用し、未登録インターフェース等により解決できない制約は `filter_map` で除外して `Instance` の登録を継続する。メソッド本体でその制約が実際に必要になった場合は、後段の `tc_impl` が型検査エラーとして検出する。

### 4. 既存テストの更新

[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) の不変条件 `I1` を確かめていた `e2e.rs:265-273` の `adr0051_i1_implementation_is_reported` は、`using` 節が本 ADR でサポート対象へ移るため、テスト名を本 ADR 番号へ改めた上で「`using` 節付き `ImplDecl` がローワリングされること」を確認するテストへ置き換える。

## 実装しないこと

- 標準ライブラリ全体を一括連結して未解決モジュールを補完するマルチファイルドライバ変更（単体コンパイル境界の前提は維持する）。
- `ImplDecl` 以外の `DataDecl` 1 件や、`Builtin.idr` 等の FFI / プリミティブ欠如（13 件）、名前解決・型推論（58 件）の解消。
- `ImplBinds` 内の `{default expr}` によるカスタム自動探索式の完全な評価（構文上 `ImplHeader` 抽出を阻害しない範囲に留める）。

## 型とデータ構造

`languages/idris2/src/lower/tables.rs` の `ImplHeader` と `read_impl_decl` の戻り値型、および `languages/idris2/src/lower/check.rs` の `Pending::Supers` を次のように変更する。

```rust
// languages/idris2/src/lower/tables.rs
pub(super) struct ImplHeader<'a> {
    pub named: Option<String>,
    pub context: Vec<&'a CstNode>,
    pub iface: &'a CstNode,
    pub heads: Vec<&'a CstNode>,
    pub using_names: Vec<String>,
    pub body: Option<&'a CstNode>,
}

pub(super) enum ReadImpl {
    Instance(Instance),
    Skipped,
    Malformed,
}
```

```rust
// languages/idris2/src/lower/check.rs (Pending::Supers の拡張)
Pending::Supers {
    key: usize,
    pos: (usize, usize),
    constraints: Vec<Constraint>,
    using_names: Vec<String>,
}
```

`using_names` は `ImplBody` 内で `Kw<'using'>` トークンより後ろかつ `Kw<'where'>` トークンより前に現れる直接の子 `Name` ノードを出現順に `clean_idr_name` した列とする。`impl_header` は `LBrack` の有無で先頭の 1 つまたは 2 つの `Name` を `named` / `iface` に割り当て、残りの `using` 後の `Name` を `using_names` に格納する。

## 不変条件

- `I1`: `using <名前>` 節を持つ `ImplDecl` は `unsupported declaration ImplDecl` にならず、親インターフェース制約解決時に指定された名前付き実装を優先して選択し、生成されたプログラムが実行可能である。
- `I2`: 定義もインポートもされていないインターフェースに対する `ImplDecl` は、`strict` モードの `build_tables` でも `unsupported declaration ImplDecl` エラーを返さず安全にスキップされる。
- `I3`: `ImplDecl` の制約列にタプル制約 `(A a, B b) =>` または未登録インターフェースの制約が含まれても、`read_impl_decl` が `unsupported declaration ImplDecl` で失敗せず、解決可能な制約のみで `Instance` を登録する。
- `I4`: `ImplDecl` が `Skipped` となった場合でも `impl_index` は加算され、後続の `ImplDecl` のシンボル番号と `tc_impl` / `lower_impl_decl` の参照先が一致する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `implementation Monoid Nat using PlusNat where ...` | `PlusNat` を親辞書に用いてコンパイル・実行できる | `I1` |
| 未宣言インターフェース `implementation Unknown D where ...` | `unsupported declaration ImplDecl` を返さず通過する | `I2` |
| `implementation (Eq a, Show a) => Wrap a where ...` | 両制約を `context` に展開してコンパイルできる | `I3` |
| `implementation UnknownC a => Eq (Box a) where ...` | `unsupported declaration ImplDecl` で落ちずに `Eq` 登録へ進む | `I3` |
| 未宣言インターフェースの `ImplDecl` の直後に有効な `ImplDecl` がある | 後続の `ImplDecl` のメソッド呼び出しが正しいシンボルで解決される | `I4` |

## 受けいれ条件

- `A1`: `cargo test -p mimoid-idris2` で `adr0108_i1_*` から `adr0108_i4_*` の全テストが通る。
- `A2`: `cargo clippy -p mimoid-idris2 --all-targets -- -D warnings` が警告なしで通る。
- `A3`: `Idris2/libs/{prelude,base}/**/*.idr`（150 ファイル）のコンパイル調査を再実行し、`unsupported declaration ImplDecl` の失敗件数が 54 件から 0 件になることを確認する。

## テスト設計

`languages/idris2/tests/adr0108.rs` を新設し、各不変条件に対応するテスト関数を `adr0108_i1_*` 〜 `adr0108_i4_*` の名前で作成する。実装前にテストを書き、現行コードで失敗することを確認してから変更を加える。

- `adr0108_i1_using_clause_selects_named_super_instance`: 親インターフェースに 2 つの名前付き実装を定義し、`using` で指定した側が選ばれることを実行結果で検証する。
- `adr0108_i2_unregistered_interface_impl_is_skipped_in_strict_mode`: 宣言・インポートされていないインターフェースの `ImplDecl` を含むファイルが `strict = true`（`compile_one`）でエラーにならず通過することを検証する。
- `adr0108_i3_tuple_and_unregistered_context_constraints_do_not_fail_impl_decl`: タプル制約付き `ImplDecl` の実行成功と、未登録制約インターフェース付き `ImplDecl` が `unsupported declaration ImplDecl` を返さないことを検証する。
- `adr0108_i4_skipped_impl_preserves_impl_index_for_following_impls`: スキップされる `ImplDecl` の後に通常の `ImplDecl` を配置し、後続のメソッド呼び出しが正しく実行されることを検証する。

また、`languages/idris2/tests/e2e.rs:265-273` の `adr0051_i1_implementation_is_reported` は `adr0108_i1_*` へ移行して整理する。

## トレードオフ

未登録インターフェースや未解決制約を含む `ImplDecl` を `strict` モードでもエラーにせずスキップまたは部分登録する設計は、単体ファイル単位での標準ライブラリ解析の通過率を大きく上げる一方、タイプミスによる未知のインターフェース実装を `build_tables` 段階で即座に検出できなくなる。ただし、その実装のメソッドが呼び出されれば型検査が `no implementation` を報告し、また `ImplDecl` 自体は構文木上で有効な宣言であるため、未知宣言を報告する [ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) の境界とも整合する。

制約解決不能時に該当制約を `filter_map` で落とす選択は、`read_fn_type` 側の既存挙動と一貫するが、仮に本来必要な辞書引数が落ちた場合は後段の `tc_impl` で辞書不足として検出されるため、誤ったコード生成へ静かに進む危険は小さい。

## 参考文献

- [6 言語と Emet の標準ライブラリコンパイル調査](../research/2026-12-17-six-languages-and-emet-stdlib-survey.md)
- [ADR 0051: 言語のフロントエンドで下ろせない宣言を報告する](0051-report-unsupported-declarations-in-language-frontends.md)
- [ADR 0057: Idris 2 のレコードとインターフェースの型検査](0057-type-checking-for-idris2-records-and-interfaces.md)
- [ADR 0062: Idris 2 の `parameters` / `using` ブロックと決定パラメータ](0062-idris2-parameters-blocks-and-determining-parameters.md)
- [languages/idris2/grammar/Idris2.hpeg](../../languages/idris2/grammar/Idris2.hpeg)
- [languages/idris2/src/lower/tables.rs](../../languages/idris2/src/lower/tables.rs)
- [languages/idris2/src/lower/check.rs](../../languages/idris2/src/lower/check.rs)
- [languages/idris2/src/lower/classes.rs](../../languages/idris2/src/lower/classes.rs)
- [languages/idris2/src/lower.rs](../../languages/idris2/src/lower.rs)
- [languages/idris2/tests/e2e.rs](../../languages/idris2/tests/e2e.rs)
