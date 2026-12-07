# Rejive v2

A minimal music player for Windows and macOS, rewritten in Rust. This replaces [Rejive](https://github.com/padgettrowell/Rejive), a WinForms/.NET player for mp3 and flac files.

Status: building v1. What to build is [`docs/spec.md`](docs/spec.md), and the work is tracked in [v1 implementation](https://github.com/padgettrowell/Rejive-v2/issues/26). The project's terms are defined in [`GLOSSARY.md`](GLOSSARY.md).

## Building

Rust is pinned by `rust-toolchain.toml`; `rustup` picks it up.

```sh
cargo test --workspace
cargo run -p rejive
```

The test audio in `testdata/audio` is committed. To regenerate it after editing `testdata/audio/manifest.toml`, install the encoders (macOS: `brew install ffmpeg vorbis-tools`) and run `python3 testdata/generate.py`.

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
