# Migration Rules (`rust-anything rules`)

- Keep every behavioral contract verified by `test/*.test.cjs` before applying architectural debt fixes.
- Normalize volatile ISO timestamps and UUIDs only at comparison boundaries (`--normalize timestamps,uuids` / `--pin-clock`); never hardcode or fake responses.
- Preserve JS `Map` insertion order with `indexmap`, ASCII case-insensitive regex semantics with `(?i-u)` or `eq_ignore_ascii_case`, and exact error classifications.
- Every `unsafe` Win32 call in Windows-specific modules must be minimal, isolated, and documented with a `// SAFETY:` comment.
