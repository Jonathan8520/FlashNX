# third_party

- `ruffle/`: [Ruffle](https://github.com/ruffle-rs/ruffle) as a git submodule, with
  FlashNX's local changes applied. What they are, and how to re-apply them after
  moving the submodule, is in [../patches/README.md](../patches/README.md).
  `../rust/Cargo.toml` takes `ruffle_core`, `ruffle_render`, `ruffle_video_software`,
  `naga-agal` and `swf` from it by path.
- `jpeg-decoder-switchfork/`: jpeg-decoder 0.3.2 with `select_worker` always returning
  `Immediate`, wired in through `[patch.crates-io]` in `../rust/Cargo.toml`. Without it,
  a JPEG over 128×128 px starts a `std::thread`, which crashes the newlib pthread shim.

The C libraries built into the `.nro` (Game_Music_Emu, libdrm_nouveau, SQLite) are in
[../cpp/third_party/](../cpp/third_party/).
