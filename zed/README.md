# Emmet LS RS for Zed

Zed extension for the [`emmet-ls-rs`](https://github.com/taisan11/emmet-ls-rs)
language server. The extension downloads the latest prebuilt binary from GitHub
Releases and registers it as the `emmet-ls-rs` language server for markup and
stylesheet languages.

## Installation (Dev Extension)

1. Download `emmet-ls-rs-zed-<version>.tar.gz` or `.zip` from
   [GitHub Releases](https://github.com/taisan11/emmet-ls-rs/releases) and
   extract it.
2. Run `zed: install dev extension` from the command palette and select the
   extracted directory (the one containing `extension.toml`).

If you cloned this repository, you can select this `zed/` directory directly.

Dev extensions are compiled to WebAssembly locally, so Rust is required.
With rustup, Zed installs the `wasm32-wasip2` target automatically.

The extension prefers a binary configured in settings or found on `PATH`:

```json
{
  "lsp": {
    "emmet-ls-rs": {
      "binary": { "path": "/path/to/emmet-ls-rs", "arguments": ["--stdio"] }
    }
  }
}
```

Server configuration goes in `initialization_options`:

```json
{
  "lsp": {
    "emmet-ls-rs": {
      "initialization_options": {
        "showSuggestionsAsSnippets": true,
        "showAbbreviationSuggestions": true,
        "preferences": { "bem.enabled": true }
      }
    }
  }
}
```

## Development

```sh
rustup target add wasm32-wasip2
cargo clippy --locked --target wasm32-wasip2 -- -D warnings
cargo build --release --locked --target wasm32-wasip2
```
