# Offline Linux Dictation System (Advanced Architecture)

This project implements a highly modular, low-latency, and offline Linux dictation experience using Rust. It features a Local ASR service, an advanced Client (with VAD and Vim integration), and a customizable LLM cleanup layer.

## Architecture

```
Microphone
    ↓
Streaming audio pipeline (dictation-client)
    ↓
Voice activity detection (VAD)
    ↓
ASR engine (stt-server over Unix socket)
    ↓
Cleanup layer (cleanup-layer pipeline)
    ↓
Injection backend (Vim RPC / Wayland / X11)
    ↓
Active application
```

## Components

1. **`stt-server`**: A standalone ASR service running over a local Unix Socket. Keeps AI models loaded in memory for fast inference without paying CLI startup costs.
2. **`dictation-client`**: Handles microphone recording, Voice Activity Detection (VAD), calls the ASR backend, pipes through the cleanup layer, and gracefully injects text into applications natively.
3. **`cleanup-layer`**: A Rust binary that accepts raw text from stdin, processes it via regex or local LLMs (Ollama / Llama.cpp), and outputs perfectly punctuated text.
4. **`dictation-bench`**: A latency and accuracy CLI benchmark tool.

## Setup & Installation

### 1. Install Workspace Binaries
Install the complete toolchain to `~/.cargo/bin`:

```bash
cargo install --path cleanup-layer
cargo install --path dictation-bench
cargo install --path stt-server
cargo install --path dictation-client
```
*(Ensure `~/.cargo/bin` is in your `$PATH`)*

### 2. Configure Prompts & Profiles
The cleanup layer uses configurable prompts (`~/.config/stt/prompts/`) and global profiles (`~/.config/stt/config.toml`).

The system comes with `default`, `notes`, `email`, and `code` modes.

### 3. Start the ASR Service
Start the unified ASR daemon in the background (or configure a systemd service for it):
```bash
# Starts listening on /tmp/stt-server.sock
stt-server &
```

## Usage

Start dictating by running the dictation client.

### Standard Auto-Detection (Wayland/X11)
```bash
dictation-client --injection auto
```

### Ultra-Low-Latency Vim Integration
If you are currently inside a Neovim instance, you can use the direct Vim RPC connection, which instantly inserts text into the buffer bypassing the window manager entirely.

Ensure Neovim is running with a known server socket (e.g. `NVIM_LISTEN_ADDRESS=/tmp/nvim.sock nvim`).
```bash
NVIM_LISTEN_ADDRESS=/tmp/nvim.sock dictation-client --injection vim
```

*(Tip: Map these client commands to a global desktop hotkey like ScrollLock!)*

## Observability

The `dictation-client` and `cleanup-layer` track sub-millisecond latencies for every phase (VAD, ASR, Cleanup, Injection).

Check the logs natively:
```bash
tail -f ~/.local/state/stt/logs/dictation-client.log
tail -f ~/.local/state/stt/logs/cleanup-layer.log
```
