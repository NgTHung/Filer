# filer-tui

`filer-tui` browses folders in a Linux terminal without a desktop window. It embeds [`filer-core`](../filer-core/README.md) and renders the pages core sends back, so listing, sorting, filtering, and error reporting behave the same as in every other Filer client. The [terminal design](../../docs/tui-design.md) defines the interaction contract this client grows toward.

## Run it

```bash
cargo run -p filer-tui -- --location ~/Documents
```

`--location` (or `-l`) defaults to the current directory. The client lists folders first, sorts by name, and hides dotfiles, because those are core's default pipeline settings.

| Key | Action |
| --- | --- |
| `q` | Quit |
| `Esc` | Dismiss the error notice on the status line |

If the folder cannot be opened, the error replaces the listing. Errors that arrive after a listing loads appear on the status line for five seconds and leave the listing in place.

Logs go to `filer-tui.log` in the system temp directory, because a file browser starts in arbitrary folders and a log per working directory would litter them. Set `RUST_LOG`, for example `RUST_LOG=debug`, to change the level from the default `info`.

## How the code fits together

The client follows the Elm architecture. Key presses and core events become a `Message`. `update` applies it to the `Model` and returns `Effect`s, such as a core command or a timer. The runtime carries out those effects, and `view` draws the model without changing it.

| Module | Owns |
| --- | --- |
| `model` | Client state, messages, and effects. It imports no rendering library. |
| `update` | The only code that changes the model, plus `init` for startup. |
| `view` | Drawing the model with Ratatui. |
| `runtime` | The embedded core, the session, and the single event receiver. |
| `utils` | Key mapping, effect-to-command translation, and the handshake. |

`update` tags every tracked core command with a `RequestId` and records it as pending. Results and errors for any other request cannot replace the current listing.

## Test it

```bash
cargo test -p filer-tui
```

Tests in `tests/` build core events as plain data, so most run without a terminal or a core. `view_test.rs` renders into Ratatui's in-memory backend, and `core_bridge_test.rs` drives startup against a real embedded core.

## License

Copyright (c) NgTHung. Licensed under the MIT license ([LICENSE](LICENSE) or <http://opensource.org/licenses/MIT>).
