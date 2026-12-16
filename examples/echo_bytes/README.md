# `echoBytes` Static Library Example ([ADR 0050](../../docs/adr/0050-call-haskell-functions-from-a-host-with-byte-strings.md))

Rust から mimoid 生成の静的ライブラリ（`echoBytes :: ByteString -> (Int, ByteString)`）を呼び出し、任意のバイト列（空、`0x00`、`0xFF`、非 UTF-8 `0xC3 0x28`、1 MiB）を往復させる例です。

- [EchoBytes.hs](EchoBytes.hs): [ADR 0050](../../docs/adr/0050-call-haskell-functions-from-a-host-with-byte-strings.md) で想定する Haskell ソース（`Data.ByteString` 使用、[ADR 0049](../../docs/adr/0049-haskell-base-library-for-peg-runtime.md) 統合後に `MIMOID_USE_HS=1` で直接コンパイル）
- [build.rs](build.rs): `MIMOID_USE_HS=1` 時は `mimoid-hs` 経由、既定時は同等の `MCOR v2` IR（`FrontendValType::Bytes`）から `mimoid::compile_frontend_core` で `libecho_bytes.a` を生成してリンク
- [src/main.rs](src/main.rs): `__mimoid_alloc` / `echoBytes` / `__mimoid_drop` / `__mimoid_heap_in_use` による境界呼び出し

実行:

```sh
cargo run --manifest-path examples/echo_bytes/Cargo.toml
```
