# Display-list fixtures

All six files come from plugin-xiu-html commit `1a9fe0420d6bfccf96a412ffecd2942bc643366a` (0BSD).

| File | Source in plugin-xiu-html |
| --- | --- |
| hello.lhdl | CLI display list from `crates/lhtml-cli/fixtures/hello.html`, 320 × 240 |
| login.lhdl | CLI display list from `examples/login.html`, 460 × 300 |
| marker.png | `crates/lhtml-cli/fixtures/marker.png` (2 × 2, drawn at 16 × 16) |
| every-item.lhdl | `crates/lhtml-display-list/fixtures/0.2/every-item.lhdl` |
| hello.png | `crates/lhtml-cli/fixtures/hello.png`, tiny-skia oracle |
| login.png | `examples/login.png`, tiny-skia oracle |

Build the CLI from the pinned tree with `cargo build --locked --offline -p lhtml-cli --bin xiu-html`, using a scratch target directory. From the tree root, run

```sh
"$CARGO_TARGET_DIR/debug/xiu-html" display-list --fixed-font --binary --width 320 --height 240 --output "$scratch/hello.lhdl" crates/lhtml-cli/fixtures/hello.html
"$CARGO_TARGET_DIR/debug/xiu-html" display-list --fixed-font --binary --width 460 --height 300 --output "$scratch/login.lhdl" examples/login.html
```

The CLI writes the host's absolute file URL into the hello image descriptor. For a portable fixture, read its output with the pinned `DisplayList::from_bytes`, assert the only image URL ends in `/marker.png`, set that URL to `"marker.png"`, and write `list.to_bytes()`. Reading that binary back must reproduce the modified list exactly. The login binary and the four files copied from the tree are byte-for-byte upstream.
