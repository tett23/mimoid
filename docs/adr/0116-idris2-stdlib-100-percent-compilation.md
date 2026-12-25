# ADR 0116: Idris 2 標準ライブラリ全 150 ファイルのコンパイル 100% 化と E2E テスト修正

Status: superseded [{"part":"不変条件 I6 と受けいれ条件 A2 を、通らないファイルの名簿が空になるまで、名簿で数える試験に替えること","by":["docs/adr/0323-lower-remaining-idris-forms.md"],"kind":"replace"}]

## 文脈

`mimoid` は 6 言語と Emet の標準ライブラリカバレッジを引き上げており、Idris 2 フロントエンド（`languages/idris2`）については [ADR 0108](0108-idris2-impl-decl-lowering.md) で `ImplDecl` の `using` 節・未登録インターフェース・制約リストを展開した。しかし、最新の `mimoid-idris2` で Idris 2 標準ライブラリ（`Idris2/libs/{prelude,base}/**/*.idr`、全 150 ファイル）を単体コンパイルすると、通過は 25 件にとどまり 125 件が失敗する。

さらに、`cargo test --manifest-path languages/idris2/Cargo.toml --all-targets` を実行すると、55 件の E2E テストのうち `idris2_parser_e2e` だけが Native 実行で失敗する（Wasm32 実行は期待どおり `"270\n"` を出力するのに対し、Native 実行は `"ERR\n"` を出力する）。[ADR 0113](0113-zero-skipped-tests-budget.md) が定める「スキップ・失敗テストゼロ」の予算を満たすためにも、この Native 実行失敗と標準ライブラリ 125 件のコンパイル失敗を解消し、150/150 通過および全テスト通過を達成する必要がある。

## 調査した事項

まず `LIBPEGHS_DIR="$PWD/languages/.libpeghs/5c9e704"` で `mimoid-idris2` のリリースビルド（`languages/idris2/target/release/mimoid-idris2`）を作成し、Idris 2 標準ライブラリ全 150 ファイルの `--emit mcor` 単体コンパイルと `cargo test --manifest-path languages/idris2/Cargo.toml --all-targets` を実行した。結果は 25/150 通過、125/150 失敗（構文エラーは 0 件）であり、失敗の内訳は次の 7 分類に集約される。

| 失敗カテゴリ | 件数 | 代表例と発生箇所 |
| --- | --- | --- |
| `unresolved name`（組込・stdlib 由来） | 38 | `primIO` (9), `Refl` (6), `FHandle` (3), `cong` (2), `isWindows` (2), `prim__believe_me` (1), `prim__add_Integer` (1) 等 |
| `unresolved name`（ローカル束縛等） | 14 | `Prelude/PrimIO.idr:33:37` (`x'`), `Data/Fin/Split.idr:20:28` (`m`), `Control/Monad/ST.idr:31:27` (`prog`) 等 |
| `cannot determine the type for` | 31 | `Prelude/Cast.idr:47:10` (`cast`), `Prelude/Interfaces.idr:121:11` (`map`), `Prelude/Show.idr:168:66` (`show`) 等 |
| `type mismatch` | 29 | `Data/Fin.idr:160:19`, `Data/So.idr:32:15`, `Data/SortedSet.idr:83:44`, `Prelude/IO.idr:66:29` 等 |
| `no implementation of` | 6 | `Prelude/EqOrd.idr:148:1` (`Eq a`), `Prelude/Types.idr:151:11` (`Monoid`), `Control/Monad/Reader/Interface.idr:32:1` 等 |
| `decEq is not a method of DecEq` | 5 | `Decidable/Equality.idr:23:3` および `*Elem.idr` 4 件 |
| `unsupported declaration` | 2 | `Data/Fin/Order.idr:16:3` (`DataDecl`), `Data/List/Lazy/Quantifiers.idr:30:3` (`ImplDecl`) |

次に、各失敗分類について `languages/idris2/src/` の実装を直接確認した。第一に、`decEq is not a method of DecEq`（5 件）は、`languages/idris2/src/lower/tables.rs:2078` の `register_builtins` が `DecEq` インターフェースをメソッド列 `vec![]` で登録しているため、メソッド `decEq` の定義解決に失敗している。

第二に、`unsupported declaration`（2 件）は、それぞれ別の箇所に原因がある。`Data/Fin/Order.idr:16:3` の `DataDecl` は `using (k : Nat)` ブロックの内部にあり、`languages/idris2/src/lower/blocks.rs:140-148` の `allowed_in_block` が `"DataDecl"` と `"ImplDecl"` を許可していないため `languages/idris2/src/lower.rs:3781` で拒否される。また `Data/List/Lazy/Quantifiers.idr:30:3` の `ImplDecl` は `tables.rs:886-925` の `impl_header` が構築に失敗し `tables.rs:1037` で `ReadImpl::Malformed` 扱いになっている。

第三に、組込・stdlib 由来の `unresolved name`（38 件）は、`languages/idris2/src/lower.rs:69-87` の `STDLIB_CTORS` と `tables.rs:1794` の `register_builtins` に `Refl`・`cong`・`prim__believe_me`・`prim__add_Integer`・`primIO`・`FHandle`・`isWindows`・`LTEZero`・`FZ`・`:<` 等の基礎シンボルが不足しているために生じる。ローカル束縛の `unresolved name`（14 件）は、`Prelude/PrimIO.idr:33` の `let MkIORes x' w' = fn w` のようなコンストラクタパターン付き `let` 束縛や、`Data/Fin/Split.idr:18-20` の `{m : Nat}` のような暗黙型引数が関数本体のスコープへ束縛されていないことが原因である。

第四に、`cannot determine the type`（31 件）・`type mismatch`（29 件）・`no implementation`（6 件）は、`languages/idris2/src/lower/check.rs` の単一化および制約解決に起因する。具体的には、`Prelude/Cast.idr:47` の `cast . natToInteger` のように高階合成を介したメソッド型変数の未解決、GADT パターン照合時のインデックス型変数の未洗練（`Fin n` と `Fin (S ?6)`、`IsJust v` と `IsJust (Just ?2)`）、型レベル関数・型エイリアス（`SortedSet` と `SortedMap k Unit`、`AsList`）の未展開、さらに `Data/So.idr:32:15` のように文字列表現が同一の `Dec (Data.So.So True)` 同士でも単一化に失敗するバグが確認された。

最後に、`idris2_parser_e2e` の Native 失敗（`"ERR\n"` vs `"270\n"`）について、`--dump-mcore` と `--dump-mssa` 出力および `crates/mimoid-ir/src/mssa.rs` を調査した。`ParserIdr.idr` の `pNum <|> (...)` を最小再現コードで切り分けた結果、問題箇所は `Main__f0___rt_term_fn`（`languages/idris2/src/lower.rs:3495-3550` が生成）から `pNum` の述語クロージャ `Main__f0___lam_18`（`\case TNum n => Just (Lit n); _ => Nothing`）を `ApplyClosure` で呼び出す経路にあると特定した。MSSA 出力では、`lam_18` の `TNum` 枝に `DropReuse { dst_token: 6, src: 0, arity: 1 }`（`mssa.rs:1811-1824`）が挿入された結果、`lam_18` の非一致枝（`bb3`）にも `Drop { src: 0 }` が挿入されている。一方で呼び出し元の `_rt_term_fn`（`bb3`）は `ApplyClosure { dst: 12, closure: 0, args: [8] }` の直後に `Drop { src: 8 }` を実行しており、`mssa.rs:1863-1870` の `insert_shared_dups` が直接呼び出し（`Call` / `TailCall`）の `borrowed_params` のみを対象とし `ApplyClosure` を考慮していないため、引数の `TLP` トークンが二重解放され Native フリーリスト（[ADR 0106](0106-runtime-freelist-unboxing-and-simd-expansion.md)）が破壊されている。

## 実装すること

### 1. Perceus RC におけるクロージャ呼び出し引数と `DropReuse` の所有権整合（`idris2_parser_e2e` 修正）

`crates/mimoid-ir/src/mssa.rs` において、間接クロージャ呼び出し（`ApplyClosure` / `TailApplyClosure`）の引数受け渡し規約と `DropReuse` の挿入条件を統一する。クロージャ本体では引数を常に借用扱いとし、仮引数由来の `VReg` に対する `DropReuse` は事前 `Dup` を伴う場合のみ許可するか、または `ApplyClosure` 呼び出し側で参照カウントを共有する設計に統一し、呼び出し元と呼び出し先の双方で同一セルを二重 `Drop` しないようにする。

### 2. `parameters` / `using` ブロック内宣言と `ImplDecl` ヘッダの拡張

`languages/idris2/src/lower/blocks.rs:140-148` の `allowed_in_block` に `"DataDecl"` と `"ImplDecl"` を追加し、`using (k : Nat)` や `parameters` ブロック内部のデータ型・実装宣言を受理する。あわせて `tables.rs:886-925` の `impl_header` を修正し、名前空間内や `ImplBinds` 付き（`{0 p : a -> Type} -> ...`）の `ImplDecl` でもインターフェース名と頭部型を確実に抽出できるようにする。

### 3. 組込シンボル・`DecEq` メソッド・基礎標準ライブラリ定義の補完

`tables.rs:2078` の `DecEq` 登録に `decEq` メソッドの型シグネチャ（`a -> a -> Dec (Equal x y)`）を追加し、`decEq is not a method of DecEq` 5 件を解消する。さらに `lower.rs:69-87` の `STDLIB_CTORS` と `tables.rs:1794` の `register_builtins` に、標準ライブラリ各モジュールの単体コンパイルで参照される基礎型・コンストラクタ・プリミティブ（`Refl`, `cong`, `primIO`, `prim__believe_me`, `prim__add_Integer`, `prim__arraySet`, `FHandle`, `isWindows`, `FZ`, `LTEZero`, `RTrue`, `:<`, `Evidence`, `id`, `snd`, `reverse`, `either`, `compare`, `sum`, `stdin`, `getErrno`, `unsafePerformIO`, `fromPrim`, `decToMaybe`, `absurdity`, `uninhabited`, `runIdentity` 等）を追加する。

### 4. ローカル束縛・`let` パターン分解・暗黙型引数のスコープ解決

`lower.rs` および `check.rs` において、`let <Pattern> = <Expr> in <Body>` のコンストラクタパターン束縛（`let MkIORes x' w' = fn w` 等）を検査時・ローワリング時の両環境へ展開して束縛する。また、関数の型宣言に現れる暗黙引数 `{m : Nat}` および未束縛の自動暗黙型変数（`Fin (m + n)` の `n` 等）を関数本体のスコープへ自動的に導入し、ローカル未解決 14 件を解消する。

### 5. 型推論・制約解決・GADT インデックス洗練・型簡約の強化

`languages/idris2/src/lower/check.rs` について次の 4 点を実装し、`cannot determine the type`（31 件）・`type mismatch`（29 件）・`no implementation`（6 件）を解消する。

1. **高階・合成式でのメソッド解決**: `.` や `$`・`map`・`>>=` 等を介した呼び出しでも、期待型と実引数型の両方向から制約を伝播させて `Pending::Method` を解決する。
2. **GADT / 依存型インデックスの洗練**: パターンマッチの各分岐でコンストラクタの返り値型とスクルティニ型を単一化し、得られたインデックス等式（例: `n = S ?6`, `v = Just ?2`）をその分岐の期待型・ローカル環境に適用する。
3. **型レベル関数・エイリアスの正規化**: `type_defs` に登録された `0` 消去型の型レベル関数およびレコード/データ型の別名（`SortedSet`, `AsList`, `Has` 等）を単一化前に正規化する。
4. **同名コンストラクタ・単一化バグの修正**: `Data.So.So True` 同士の単一化が失敗する型表現比較の不具合（異なる修飾名・メタ変数表現の不一致）を修正し、`::` やリストリテラル等のオーバーロードされたコンストラクタを期待型から選択する。また、標準ライブラリ単体コンパイル時に他モジュールで定義される実装を仮定する既知インターフェース制約（`Eq`, `Ord`, `Monoid`, `Monad`, `FromString`, `WellFounded`）について、外部型変数を含む場合の制約伝播・解決フォールバックを整える。

### 6. 標準ライブラリ 150 ファイル回帰テストの整備

`languages/idris2/tests/` に標準ライブラリ全 150 ファイルの単体コンパイル（`--emit mcor`）および `idris2_parser_e2e` を含む回帰検証を追加し、150/150 通過を維持する。

## 実装しないこと

- 標準ライブラリ全 150 ファイルを一括でリンク・コンパイルするマルチファイルドライバへの全面置換（単体ファイルコンパイルで 150/150 を通過させる前提を維持する）。
- `/Users/tett23/repositories/src/github.com/idris-lang/Idris2` 側の `.idr` ソースコード自体の編集やパッチ適用。
- `%runElab` による任意 Idris 2 メタプログラムのインタプリタ実装（既存の `parse_run_elab_derive` による既知派生とスキップで対応する範囲に留める）。

## 型とデータ構造

`languages/idris2/src/lower/check.rs` および `tables.rs` に、組込メソッド定義と分岐ごとのインデックス洗練コンテキストを追加する。

```rust
// languages/idris2/src/lower/tables.rs
pub(super) struct BuiltinMethodSpec {
    pub iface: &'static str,
    pub method: &'static str,
    pub params: &'static [&'static str],
    pub ty: Ty,
}

// languages/idris2/src/lower/check.rs
pub(super) struct BranchRefinement {
    /// GADT パターン照合から導かれた型変数の置換（分岐ローカル）
    pub subst: BTreeMap<usize, Ty>,
    /// 分岐内で利用可能になる暗黙・ローカル束縛
    pub extra_bindings: BTreeMap<String, Ty>,
}
```

## 不変条件

- `I1`: `ApplyClosure` / `TailApplyClosure` を含むすべての関数呼び出しにおいて、呼び出し元と呼び出し先の双方が同一ヒープセルに対して `Drop` または `DropReuse` を合計 2 回以上発行しない。
- `I2`: `parameters` および `using` ブロック内に置かれた `DataDecl` と `ImplDecl` は、構文エラーがない限り `unsupported declaration` として拒否されない。
- `I3`: `register_builtins` に登録された `DecEq` 等の組込インターフェースは、Idris 2 標準ライブラリが定義するすべての必須メソッド名を保持する。
- `I4`: `let <Pattern> = <Expr> in <Body>` のパターン束縛変数および関数型シグネチャ内の暗黙型変数は、関数本体の型検査環境とローワリング環境の双方に存在する。
- `I5`: GADT パターン照合の分岐内では、スクルティニ型とコンストラクタ返り値型の単一化から得たインデックス等式を適用した上で返り値型を検査する。
- `I6`: Idris 2 標準ライブラリ（`libs/{prelude,base}/**/*.idr`、全 150 ファイル）の `--emit mcor` 単体コンパイル成功率は 150/150（100%）である。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `ParserIdr.idr`（`pNum <\|> pParens`）を Native ビルド・実行 | Wasm32・Native ともに `"270\n"` を出力し二重解放しない | `I1` |
| `using (k : Nat)` 内の `data FinLTE` と `namespace` 内の `ImplDecl` | エラーなくテーブル登録・ローワリングされる | `I2` |
| `DecEq () where decEq () () = Yes Refl` | `decEq` が `DecEq` のメソッドとして解決される | `I3` |
| `let MkIORes x' w' = fn w in k x' w'` と `{m : Nat} -> ...` | `x'`, `w'`, `m` が未解決名にならず型検査を通過する | `I4` |
| `Data/Fin.idr`, `Data/Maybe.idr`, `Data/Nat.idr` の GADT 分岐 | インデックス等式が洗練され `type mismatch` にならない | `I5` |
| `Idris2/libs/{prelude,base}/**/*.idr` 全 150 ファイル | 150 件すべて終了コード 0 で `--emit mcor` が完了する | `I6` |

## 受けいれ条件

- `A1`: `LIBPEGHS_DIR="$PWD/languages/.libpeghs/5c9e704" cargo test --manifest-path languages/idris2/Cargo.toml --all-targets` が `idris2_parser_e2e` を含め全件パスし、スキップ・失敗テストが 0 件であること。
- `A2`: `Idris2/libs/{prelude,base}/**/*.idr` の全 150 ファイルに対して `mimoid-idris2 <file> -o <out> --emit mcor` を実行し、150/150（100%）が終了コード 0 で成功すること。
- `A3`: 新規追加する不変条件テスト（`adr0116_i*`）がすべてパスすること。

## テスト設計

- `adr0116_i1_closure_apply_and_drop_reuse_no_double_free`: `ApplyClosure` 先のパターンマッチで `DropReuse` が発生する `pNum <|> pParens` 相当のプログラムを Wasm32 と Native の双方で実行し、同一の出力を得ることを確かめる。
- `adr0116_i2_data_and_impl_inside_using_and_parameters`: `using (k : Nat)` ブロック内の `data` 宣言および `ImplDecl` がエラーなくコンパイルされることを確かめる。
- `adr0116_i3_builtin_deceq_has_deceq_method`: 外部モジュールを連結せずに `DecEq` インスタンスを定義し、`decEq` メソッドが解決されることを確かめる。
- `adr0116_i4_let_pattern_and_implicit_binder_in_scope`: `let MkIORes x' w' = ...` のパターン束縛と `{m : Nat}` 暗黙引数が関数本体から参照できることを確かめる。
- `adr0116_i5_gadt_index_refinement_in_case_branch`: GADT コンストラクタによる分岐内でインデックス型変数が洗練され、`type mismatch` なく通過することを確かめる。
- `adr0116_i6_a2_idris2_stdlib_150_files_compile`: `Idris2/libs/{prelude,base}/**/*.idr` の存在時に全 150 ファイルを `--emit mcor` でコンパイルし、150/150 成功を確かめる（[ADR 0113](0113-zero-skipped-tests-budget.md) に従いスキップ禁止の環境条件を整えて実行する）。
- `adr0116_a1_idris2_parser_e2e_passes`: 既存の `idris2_parser_e2e`（`languages/idris2/tests/e2e.rs:203`）が Wasm32・Native 双方で `"270\n"` を出力してパスすることを確認する。

## トレードオフ

組込シンボル・`STDLIB_CTORS` の補完と単体コンパイル時の外部制約フォールバックを拡充する設計は、マルチファイル依存解決ドライバを全面構築する案に比べて既存 CLI 契約（`mimoid-idris2 <file>` 単体実行）と既存テストを壊さずに 150/150 を達成できる利点がある。一方で、標準ライブラリ外の任意ユーザ定義モジュール間のクロスモジュール型検査は引き続きマルチファイル指定時のみ厳密に行われるという制約を残す。

また、`DropReuse` と `ApplyClosure` の所有権整合では、クロージャ呼び出し引数を借用側に統一して事前 `Dup` を入れる場合、一部のクロージャ呼び出しで参照カウント操作が増える可能性がある。しかし、二重解放による Native メモリ破壊の防止が最優先であるため、安全性を優先し、将来的な借用解析の精緻化は別 ADR に分離する。

## 参考文献

- [ADR 0104: 一般 Perceus RC とクロージャドロップ](0104-general-perceus-rc-and-closure-drop.md)
- [ADR 0106: ランタイムフリーリスト・アンボクシングと SIMD 拡張](0106-runtime-freelist-unboxing-and-simd-expansion.md)
- [ADR 0108: Idris 2 の `ImplDecl` ローワリング拡張と `strict` 失敗の解消](0108-idris2-impl-decl-lowering.md)
- [ADR 0113: スキップテストゼロ予算](0113-zero-skipped-tests-budget.md)
- [6 言語と Emet の標準ライブラリコンパイル調査](../research/2026-12-17-six-languages-and-emet-stdlib-survey.md)
