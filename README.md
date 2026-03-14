# Offline Linux Dictation System

Local speech-to-text for Linux with:

- `stt-server` for ASR over a Unix socket or TCP
- `dictation-client` for microphone capture, cleanup, and text injection
- `cleanup-layer` for post-processing as a one-shot CLI or warm service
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

Warm service options:

```text
dictation-client
  -> stt-server (Unix socket or TCP)
  -> cleanup-layer (process, Unix socket, TCP, or SSH process)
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
- installs `stt-server.service`, `cleanup-layer.service`, and `stt-dictation-hotkey.service`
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
tail -f ~/.local/state/stt/logs/cleanup-layer.log.*
```

Structured metrics:

```bash
tail -f ~/.local/state/stt/metrics/dictation-client.jsonl
dictation-bench summary
```

Saved captures for identical-input replay:

```bash
ls ~/.local/state/stt/captures/
dictation-bench replay --audio-file ~/.local/state/stt/captures/<capture>.wav
```

Warm cleanup service:

```bash
systemctl --user status cleanup-layer.service
dictation-client --cleanup-socket /tmp/stt-cleanup.sock
```

Remote or forwarded comparisons:

```bash
dictation-client --stt-tcp-addr 127.0.0.1:7001
dictation-client --cleanup-tcp-addr 127.0.0.1:7002
dictation-client --cleanup-ssh-host chuck@7910
dictation-bench cleanup --backend ollama --mode socket --socket /tmp/stt-cleanup.sock
dictation-bench replay --audio-file ~/.local/state/stt/captures/<capture>.wav --cleanup-socket /tmp/stt-cleanup.sock --cleanup-ssh-host chuck@7910 --cleanup-tcp-addr 127.0.0.1:7002 --stt-tcp-addr 127.0.0.1:7001
dictation-bench summary
```

## Docs

- [Repository Layout](docs/REPO_LAYOUT.md)
- [Getting Started](docs/guides/GETTING_STARTED.md)
- [Timing Pipeline Handoff](docs/guides/TIMING_PIPELINE_HANDOFF.md)
- [Fixes and Improvements](docs/guides/FIXES_AND_IMPROVEMENTS.md)
- [Architecture Notes](docs/design/ADVANCED_ARCHITECTURE_EXTENSIONS.md)
- [Implementation Notes](docs/notes/IMPLEMENT_THIS.md)
- [Next Steps](docs/notes/NEXT_IMPLEMENTATION_STEPS.md)
