# Offline Linux Dictation System

Local speech-to-text for Linux with:

- `stt-server` for ASR over a Unix socket
- `dictation-client` for microphone capture, cleanup, and text injection
- `cleanup-layer` for post-processing
- `dictation-bench` for benchmarks

## Current Supported Desktop Path

The maintained desktop setup is:

`Ctrl+S` -> GNOME custom keybinding -> `systemctl --user start stt-dictation-hotkey.service` -> `dictation-client`

Behavior:

- press `Ctrl+S` to start dictation
- speak
- pause briefly to stop
- cleaned text is injected at the cursor

This is the supported path for this repo right now. It is not strict release-to-stop.

## Architecture

```text
Microphone
  -> dictation-client
  -> stt-server
  -> cleanup-layer
  -> eitype / wtype / xdotool injection
  -> active application
```

## Install

Use the setup script on Fedora GNOME:

```bash
bash scripts/setup_stt_pipeline.sh
```

That script:

- installs system dependencies
- installs `voxtype`
- installs the Rust binaries into `~/.cargo/bin`
- installs `stt-server.service` and `stt-dictation-hotkey.service`
- configures the GNOME `Ctrl+S` custom keybinding

## Manual Build

```bash
cargo install --path cleanup-layer --force
cargo install --path dictation-bench --force
cargo install --path stt-server --force
cargo install --path dictation-client --force
```

## Usage

Desktop:

```text
Focus a text field -> Ctrl+S -> speak -> pause -> text appears
```

Direct:

```bash
dictation-client --injection auto
```

Neovim RPC:

```bash
NVIM_LISTEN_ADDRESS=/tmp/nvim.sock dictation-client --injection vim
```

## Verification

Quick checks:

```bash
bash tests/verify_hotkey_service.sh
bash tests/verify_system.sh
```

Useful logs:

```bash
tail -f ~/.local/state/stt/logs/dictation-client.log.*
tail -f ~/.local/state/stt/logs/stt-server.log.*
```

## Docs

- [Repository Layout](docs/REPO_LAYOUT.md)
- [Getting Started](docs/guides/GETTING_STARTED.md)
- [Fixes and Improvements](docs/guides/FIXES_AND_IMPROVEMENTS.md)
- [Architecture Notes](docs/design/ADVANCED_ARCHITECTURE_EXTENSIONS.md)
- [Implementation Notes](docs/notes/IMPLEMENT_THIS.md)
- [Next Steps](docs/notes/NEXT_IMPLEMENTATION_STEPS.md)
