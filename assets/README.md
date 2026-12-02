# assets

Bundled into the final `.nro` / consumed by the build:

- `icon.jpg`: 256×256 JPEG icon shown by hbmenu (wired via `--icon=` in `cpp/Makefile`).
- `banner.png`: 720×144 RGBA logo, embedded via `include_bytes!` in
  [../rust/src/library.rs](../rust/src/library.rs) and drawn in the launcher's top bar.
- `flashpoint.png`: the Flashpoint Archive's logo (its colorized version from
  <https://flashpointarchive.org/branding>, cropped to the arrow and resized to
  128 px), under CC BY 4.0, credited in About (beside it) and the main README. Drawn on the
  importer's search button, shelf titles and results page.
- `cacert.pem`: Mozilla CA bundle for libcurl HTTPS (Flashpoint, archive.org, updates,
  bug reports), embedded via `include_bytes!` in [../rust/src/net.rs](../rust/src/net.rs)
  and written to `sdmc:/switch/FlashNX/cacert.pem` on first boot.

`FlashNX.nacp` (title, author, version) is generated at build time in `cpp/` by
`switch_rules` from the `APP_*` vars in `cpp/Makefile`.

## screenshots/

Captures used in the project README only, not shipped in the `.nro`.
