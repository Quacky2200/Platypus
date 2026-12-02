# Credits

The stems and the explosion in `music/` are synthesised by `tools/make_stems.rs` (plain Rust, no
crates) and are free to use (CC0):

    rustc -O --edition 2024 tools/make_stems.rs -o make_stems.exe
    ./make_stems.exe assets/music
