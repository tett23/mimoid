# ADR 0081: OCaml の Sys 定数モジュールと Bigarray プリミティブを下ろす

Status: superseded [{"part":"`max_string_length` と `max_array_length` の値","by":["docs/adr/0258-refuse-unrepresentable-array-lengths.md"],"kind":"replace"},{"part":"`Sys.int_size` の値","by":["docs/adr/0312-follow-each-languages-numbers-and-bounds.md"],"kind":"replace"}]

## 文脈

[ADR 0064](0064-ocaml-standard-library-from-source-and-local-opens.md) は ocaml/ocaml の `stdlib/` から OCaml の標準ライブラリを取り込み、主要なモジュールを `languages/ocaml/lib/stdlib/` に置いた。
しかし ocaml/ocaml の配布物は `sys.ml` ではなくビルド時に版番号や環境値を埋める `sys.ml.in` を持つため、`languages/ocaml/lib/stdlib/` には `Sys` モジュールが含まれていない。
そのため `base64-3.5.2/src/base64.ml` の 73 行目が参照する `Sys.big_endian` や、組み込み済み標準ライブラリ内の `Sys.word_size`、`Sys.int_size`、`Sys.max_string_length`、`Sys.max_array_length`、`Sys.opaque_identity` が `unresolved name` で止まる。

あわせて、標準ライブラリの `bigarray.ml` と外部ライブラリ `bigstringaf-0.10.0/lib/bigstringaf.ml` の 11 行目が使う `%caml_ba_dim_1` をはじめとする `%caml_ba_*`、`caml_ba_*`、`%caml_bigstring_*` の組み込み演算が `languages/ocaml/src/externs.rs` に無い。
`Bigarray.Array1.create` や `Bigarray.kind_size_in_bytes` は `Sys.word_size` にも依存するため、`Sys` モジュールと `Bigarray` プリミティブは同じ問題群としてまとめて設計し実装する必要がある。

## 調査した事項

`languages/ocaml/lib/stdlib/` の `rg -n 'Sys\.'` により、組み込み済み標準ライブラリだけで 9 個のファイルが `Sys` を参照していることを確認した。
`int.ml`（47 から 109 行目）は `Sys.int_size > 32` を見て 64 ビット用のビット走査に分岐し、`bytes.ml`（433 行目）は `Sys.max_string_length` を使う。
`hashtbl.ml`、`ephemeron.ml`、`weak.ml`、`obj.ml` は `Sys.max_array_length` を使い、`random.ml` は `Sys.ocaml_version` と `Sys.int_size` を使い、`camlinternalLazy.ml` は `Sys.opaque_identity` を使い、`bigarray.ml`（86 から 87 行目）は `Sys.word_size` を使う。
また `filename.ml` と `hashtbl.ml` は `Sys.os_type` や `Sys.getenv` を、`arg.ml` は `Sys.argv` を参照する。

`Bigarray` と関連プリミティブについては、`languages/ocaml/lib/stdlib/bigarray.ml` と検査用ライブラリ群の `.ml` ファイルで参照される組み込み名を調べた。
compiler primitive である `%` 接頭辞の演算は `%caml_ba_dim_1`、`%caml_ba_dim_2`、`%caml_ba_dim_3`、`%caml_ba_ref_1`、`%caml_ba_ref_2`、`%caml_ba_ref_3`、`%caml_ba_set_1`、`%caml_ba_set_2`、`%caml_ba_set_3`、`%caml_ba_unsafe_ref_1`、`%caml_ba_unsafe_ref_2`、`%caml_ba_unsafe_ref_3`、`%caml_ba_unsafe_set_1`、`%caml_ba_unsafe_set_2`、`%caml_ba_unsafe_set_3` の 15 種に加えて、`bigstringaf.ml` 等が使う `%caml_bigstring_get16`、`%caml_bigstring_get16u`、`%caml_bigstring_get32`、`%caml_bigstring_get32u`、`%caml_bigstring_get64`、`%caml_bigstring_get64u`、`%caml_bigstring_set16`、`%caml_bigstring_set16u`、`%caml_bigstring_set32`、`%caml_bigstring_set32u`、`%caml_bigstring_set64`、`%caml_bigstring_set64u` の 12 種がある。
さらに `bigarray.ml` の `Genarray`、`Array0`、`Array1`、`Array2`、`Array3` は `caml_ba_create`、`caml_ba_num_dims`、`caml_ba_dim`、`caml_ba_kind`、`caml_ba_layout`、`caml_ba_get_generic`、`caml_ba_set_generic`、`caml_ba_get_1`、`caml_ba_get_2`、`caml_ba_get_3`、`caml_ba_set_1`、`caml_ba_set_2`、`caml_ba_set_3`、`caml_ba_sub`、`caml_ba_slice`、`caml_ba_blit`、`caml_ba_fill`、`caml_ba_change_layout`、`caml_ba_reshape` の各 C プリミティブを宣言している。

## 実装すること

### Sys モジュールの同梱と定義値

`languages/ocaml/lib/stdlib/sys.ml` を追加して `languages/ocaml/src/stdlib.rs` の `EMBEDDED` に登録し、`languages/ocaml/lib/NOTICE` に由来を記録する。
mimoid の `int` は 64 ビット幅でありリトルエンディアン環境を標的とするため、`Sys` の定数と型は次の値に固定する。

| 名前 | 値または型 | 理由 |
| --- | --- | --- |
| `big_endian` | `false` | mimoid の固定幅読み書きはリトルエンディアンとする |
| `word_size` | `64` | `Bigarray.kind_size_in_bytes` と 64 ビット整数表現に合わせる |
| `int_size` | `64` | `Int` と `Random` が 64 ビット前提のビットシフトを使うため |
| `max_string_length` | `max_int` | mimoid の `Bytes` は 64 ビット長を扱えるため |
| `max_array_length` | `max_int` | `Array` と `Hashtbl` が 64 ビット長で計算するため |
| `os_type` | `"Unix"` | 標準のパス区切りと改行規則を固定するため |
| `unix` / `win32` / `cygwin` | `true` / `false` / `false` | `os_type` と整合させるため |
| `backend_type` | `Native` | `Sys.backend_type` の代数的データ型を提供する |
| `ocaml_version` | `"5.5.2"` | `languages/ocaml/lib/NOTICE` の標準ライブラリ版と一致させる |
| `io_buffer_size` | `65536` | OCaml 5.5.2 の規定値に合わせる |
| `interactive` | `ref false` | 対話実行ではないため |
| `argv` | `[| "" |]` | コマンドライン引数を持たない実行単位の最小値とする |
| `opaque_identity` | `external opaque_identity : 'a -> 'a = "%opaque"` | `externs.rs` で恒等演算として下ろす |
| `Break` / `Immediate64` | 例外 `Break` とサブモジュール `Immediate64` | 標準ライブラリが参照する型と構築子を揃える |

ファイルシステム、シグナルハンドラ、プロセス実行に関する関数（`getenv`、`getenv_opt`、`file_exists`、`signal`、`command` など）はホスト環境へ抜けず純粋な決定論的スタブとして定義し、`getenv` は `Not_found` を投げ、`getenv_opt` は `None` を返し、ホスト操作が無い処理は `Sys_error` を投げるか無操作を返す。

### Bigarray 値の表現とオフセット共有

`Bigarray` の値（`Genarray.t`、`Array0.t`、`Array1.t`、`Array2.t`、`Array3.t`）は、`languages/ocaml/src/externs.rs` で共通の 7 欄構築子 `_Bigarray` として表現する。
構築子のタグには他の一意な構築子と衝突しない識別子を用い、欄は左から順に `is_bytes`（真偽値）、`kind`（`Bigarray.kind` の値）、`layout`（`Bigarray.layout` の値）、`dims`（各次元長の `Array`）、`offset`（バッキングバッファ先頭からの要素オフセット `int`）、`bytes_data`（バイト列バッファ）、`array_data`（汎用要素 `Array`）とする。
`Bytes` と汎用 `Array` を一つの欄へ混在させると Wasm ターゲットでヒープ型が衝突するため、欄 5 と欄 6 に分離し、`Char` のようにバイト表現が自然な種別では `is_bytes = true` として `bytes_data` を使い、それ以外の種別では `is_bytes = false` として `array_data` を使う。
なお `%caml_bigstring_*` の 16 ビット、32 ビット、64 ビット固定幅読み書きはバイト列表現を必要とするため、`Char` と `Int8_signed` および `Int8_unsigned` を `is_bytes = true` に分類する。

`caml_ba_sub` と `caml_ba_slice` は `bytes_data` または `array_data` を複製せず同じ参照を引き継ぎ、`offset` と `dims` だけを更新した新しい `_Bigarray` 構築子を返す。
これにより部分配列への書き込みが元の `Bigarray` に反映される OCaml の別名意味論を満たす。

### Bigarray と Bigstring プリミティブの下ろし

`languages/ocaml/src/externs.rs` の組み込み表に以下の演算を追加する。

- 生成と問い合わせ: `caml_ba_create`、`caml_ba_num_dims`、`caml_ba_dim`、`caml_ba_kind`、`caml_ba_layout`、`%caml_ba_dim_1`、`%caml_ba_dim_2`、`%caml_ba_dim_3`。
- 要素アクセス: `%caml_ba_ref_1`、`%caml_ba_ref_2`、`%caml_ba_ref_3`、`%caml_ba_set_1`、`%caml_ba_set_2`、`%caml_ba_set_3`、`%caml_ba_unsafe_ref_1`、`%caml_ba_unsafe_ref_2`、`%caml_ba_unsafe_ref_3`、`%caml_ba_unsafe_set_1`、`%caml_ba_unsafe_set_2`、`%caml_ba_unsafe_set_3`、`caml_ba_get_1`、`caml_ba_get_2`、`caml_ba_get_3`、`caml_ba_set_1`、`caml_ba_set_2`、`caml_ba_set_3`、`caml_ba_get_generic`、`caml_ba_set_generic`。
- 部分ビューと一括操作: `caml_ba_sub`、`caml_ba_slice`、`caml_ba_blit`、`caml_ba_fill`、`caml_ba_change_layout`、`caml_ba_reshape`。
- Bigstring 固定幅アクセス: `%caml_bigstring_get16`、`%caml_bigstring_get16u`、`%caml_bigstring_get32`、`%caml_bigstring_get32u`、`%caml_bigstring_get64`、`%caml_bigstring_get64u`、`%caml_bigstring_set16`、`%caml_bigstring_set16u`、`%caml_bigstring_set32`、`%caml_bigstring_set32u`、`%caml_bigstring_set64`、`%caml_bigstring_set64u`。

C レイアウトでは添字は 0 始まりかつ最終次元が連続する行優先とし、Fortran レイアウトでは添字は 1 始まりかつ先頭次元が連続する列優先とする。
次元数の不一致や範囲外の添字および `caml_ba_blit` の形状不一致に対しては、安全版では `Invalid_argument` を投げる。
`%caml_bigstring_*` の境界検査は [ADR 0064](0064-ocaml-standard-library-from-source-and-local-opens.md) の `%caml_bytes_*` と同じ幅検査を `offset` と `dim1` に基づいて行い、`unsafe` 版（`u` 接尾辞付き）は境界検査を省く。
あわせて `Sys.opaque_identity` が使う `%opaque` も恒等関数として組み込み表に加える。

## 実装しないこと

- 外部ファイルの mmap マッピング（`Unix.map_file`）と永続ファイル記述子に基づく `Bigarray` 生成。
- C の数値演算ライブラリ（BLAS や LAPACK など）と直接メモリポインタを共有するための生ポインタ取得。
- ホスト OS の環境変数や実ファイルシステムへのアクセスを伴う `Sys.getenv` 実装（[ADR 0018](0018-host-effects-metering-and-embed-abi.md) のホスト効果対象外とする）。

## 不変条件

- `I1`: `Sys.big_endian`、`Sys.word_size`、`Sys.int_size`、`Sys.max_string_length`、`Sys.max_array_length`、`Sys.os_type`、`Sys.unix`、`Sys.backend_type`、`Sys.ocaml_version`、`Sys.opaque_identity` は下ろせて定義どおりの値を返す。
- `I2`: `Bigarray.Array1.create`、`Array2.create`、`Array3.create`、`Genarray.create` で C レイアウトと Fortran レイアウトの配列を生成し、`dim` と `dims` と `kind` と `layout` を正しく取得できる。
- `I3`: `%caml_ba_ref_{1,2,3}`、`%caml_ba_set_{1,2,3}`、`get`/`set`、`unsafe_get`/`unsafe_set` は C レイアウトと Fortran レイアウトの添字変換に従って読み書きでき、安全版は範囲外で `Invalid_argument` を投げる。
- `I4`: `sub` と `slice` は元の `Bigarray` とバッキングストアを共有し、部分配列への書き換えが親配列から読める。
- `I5`: `%caml_bigstring_{get,set}{16,32,64}` とその `u` 版は `char` および `int8_unsigned` の 1 次元 `Bigarray`（`sub` によるオフセット付きを含む）に対してリトルエンディアンで読み書きでき、安全版は範囲外で `Invalid_argument` を投げる。
- `I6`: `blit`、`fill`、`change_layout`、`reshape` は仕様どおりに要素を複製、充填、次元再構成し、不正な形状では `Invalid_argument` を投げる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `Sys.big_endian`、`Sys.word_size`、`Sys.int_size`、`Sys.os_type`、`Sys.ocaml_version` を出力 | `false`、`64`、`64`、`"Unix"`、`"5.5.2"` | `I1` |
| `Sys.opaque_identity 42` | `42` | `I1` |
| `Bigarray.Array1.create Bigarray.int Bigarray.c_layout 4` の `dim` と `Array2.create` の `dim1`/`dim2` | `4` と指定の 2 次元寸法 | `I2` |
| `Array2.create Bigarray.int Bigarray.fortran_layout 2 3` の `(1, 1)` と `(2, 3)` の読み書き、および `(0, 1)` の読取 | 値が一致し、`(0, 1)` は `Invalid_argument` | `I3` |
| `Array1.sub` で切り出したビューへ `set` した後の親配列の対応位置の `get` | 書き換えた値と一致 | `I4` |
| `char` の `Array1`（`sub` ビュー含む）に対する `%caml_bigstring_set16` / `get16` / `set32` / `get32` / `set64` / `get64` と範囲外アクセス | リトルエンディアン値が往復し、範囲外は `Invalid_argument` | `I5` |
| `Array1.blit`、`Array1.fill`、`change_layout`、`reshape` の結果 | 要素値と寸法が OCaml の仕様と一致 | `I6` |

## 受けいれ条件

- `A1`: 境界の表の各行のテストがネイティブと Wasm の両方で通る。
- `A2`: `common` と `ocaml` の既存テストおよび `cargo clippy --all-targets -- -D warnings` がエラー無く通る。
- `A3`: 選定済み 10 ライブラリの `.lenient.files` を再実行し、`Sys.big_endian`（`mirage_ocaml-cohttp`）と `%caml_ba_dim_1`（`mirage_irmin`）のエラーが解消されたことを確認して結果を記録する。

## テスト設計

`languages/ocaml/tests/adr0081.rs` を作成し、境界の表の行ごとに `adr0081_i1_...` から `adr0081_i6_...` のテストを先に書いて失敗することを確認してから実装する。
`I1` から `I6` の各テストはネイティブ実行と Wasm 実行の両方で出力および捕捉された例外結果を検証する。
`A3` はリリースビルドの CLI を 10 ライブラリへ再実行して確認する。

## トレードオフ

`Bigarray` を Wasm の線形メモリ配列ではなく IR 上の 7 欄構築子で表現する選択により、ランタイム ABI やガベージコレクタの仕様を変えずに `sub` による別名共有と `Bytes`/`Array` の型分離を安全に実現できる。
代わりに、1 要素あたりタグ付き値や 1 バイト配列を介するため、密な数値計算における生配列並みのメモリ帯域は得られないが、型安全性と全バックエンドでの一貫性を優先する。

## 参考文献

- [ADR 0018](0018-host-effects-metering-and-embed-abi.md)
- [ADR 0064](0064-ocaml-standard-library-from-source-and-local-opens.md)
- [languages/ocaml/lib/stdlib/bigarray.ml](../../languages/ocaml/lib/stdlib/bigarray.ml)
- [languages/ocaml/src/stdlib.rs](../../languages/ocaml/src/stdlib.rs)
- [languages/ocaml/src/externs.rs](../../languages/ocaml/src/externs.rs)
