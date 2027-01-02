# QuietNext external extensions

- `xiangqi/` — Pikafish Chinese chess external extension (`quietnext_xiangqi_qext`, Rust cdylib, `.qxext` package with the bundled Pikafish engine, NNUE weights and licenses).
- `package_qxext.py` — package a manifest + native library + bundled assets into a `.qxext` ZIP archive.

Full format and Rust Extension ABI rules: [`../docs/EXTENSIONS.md`](../docs/EXTENSIONS.md).
