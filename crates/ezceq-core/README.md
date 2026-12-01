# ezceq-core

A Rust reader for BE-Bridge 7.0 CEQ files. It extracts component records, pipe and duct attributes, port references, and resolved connections. The returned document owns the source bytes so callers can inspect an unsupported record by its starting line.

```rust
use ezceq_core::{read_ceq, CeqError, ReadOptions, TextEncoding};

fn component_count(bytes: &[u8]) -> Result<usize, CeqError> {
    let options = ReadOptions { encoding: TextEncoding::Cp932 };
    let document = read_ceq(bytes, &options)?;
    Ok(document.parts.len())
}
```

A bad header or unsupported format version returns `CeqError`. For a recognized document, inspect `diagnostics` and `has_errors()` before using a partial result. Port numbers and record lines start at 1. [Python API, CLI and sample files](https://github.com/monozukuri-ai/ezceq)
