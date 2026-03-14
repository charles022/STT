# Timing Pipeline Handoff

This document captures the timing and offload work completed so far, the original goals, the current state of the code, and the exact point where work paused so it can be resumed later without rediscovery.

## Original Goals

1. Isolate how much time is used for each portion:
   - calling and recording audio
   - the first layer for raw transcription
   - the cleanup layer
2. If either the first layer for raw transcription or the second layer for cleanup is slowing us down, determine whether it can be made faster by:
   - using a Rust-based implementation
   - keeping the model active and waiting for input in the background instead of starting it for each request
3. Determine whether either layer can be sped up by GPU processing on the SSH server, while timing:
   - transmission time to the server
   - transmission time back from the server
   - the size of the data sent and received
   - the time spent processing on the remote GPU path

## High-Level Decisions Made

- The repo was reset to a local-first default rather than making remote cleanup the default runtime path.
- Instrumentation was added before making more performance claims.
- Cleanup was extended into both:
  - one-shot CLI mode
  - warm service mode over Unix socket or TCP
- `stt-server` was extended from Unix-socket-only to Unix socket or TCP.
- `dictation-client` was extended to:
  - record structured per-run metrics
  - save the captured WAV for later replay
  - call ASR over Unix socket or TCP
  - call cleanup by local process, Unix socket, TCP, or SSH process
- `dictation-bench` was extended to:
  - summarize the JSONL metrics file
  - replay one saved WAV through multiple paths so identical audio can be compared

## Current Runtime Behavior

As of the latest source state:

- Recording is back to hold-to-talk.
- The shortcut is intended to listen only while `Ctrl+s` is held.
- Transcription and cleanup begin only after recording has stopped.
- There is no streaming ASR and no overlapping cleanup during speech capture.

Important:
- The last live reinstall happened before the most recent switch back to hold-to-talk.
- If this behavior needs to take effect in the running environment, rerun:

```bash
bash scripts/reinstall_runtime_binaries.sh
```

## What Was Implemented

### 1. Per-run timing metrics

`dictation-client` now writes one JSONL record per run to:

```text
~/.local/state/stt/metrics/dictation-client.jsonl
```

That record includes:

- capture duration
- captured audio byte size
- ASR transport type and target
- ASR connect/send/receive/total timing
- ASR server-side processing timing
- ASR audio and transcript byte sizes
- cleanup transport type and target
- cleanup setup/send/receive/total timing
- cleanup processing timing
- cleanup input and output byte sizes
- cleanup backend/mode metadata
- cleanup LLM spawn and wait timing when available
- injection time
- total end-to-end time

### 2. Saved capture replay

Each dictation run also saves a WAV to:

```text
~/.local/state/stt/captures/
```

This was added specifically so one real utterance can be replayed later through multiple candidate paths without recording separate takes.

### 3. Warm cleanup service

A warm cleanup service was added:

- binary mode: `cleanup-layer --server`
- Unix socket default: `/tmp/stt-cleanup.sock`
- optional TCP bind for remote or forwarded use

A user service file was also added:

```text
config/cleanup-layer.service
```

### 4. TCP-capable ASR server

`stt-server` can now serve either:

- Unix socket
- TCP via `--tcp-bind`

This is the mechanism intended for remote or SSH-forwarded ASR comparisons.

### 5. Replay and summary tooling

`dictation-bench` now supports:

- `summary` for JSONL metrics aggregation
- `replay` for replaying one saved WAV through multiple paths
- `cleanup` for cleanup-only comparisons across process/socket/TCP/SSH modes

## Files Touched For This Work

Core implementation:

- `dictation-client/src/main.rs`
- `stt-server/src/main.rs`
- `cleanup-layer/src/main.rs`
- `dictation-bench/src/main.rs`

Service and runtime wiring:

- `config/stt-dictation-hotkey.service`
- `config/cleanup-layer.service`
- `scripts/setup_stt_pipeline.sh`
- `scripts/reinstall_runtime_binaries.sh`

Reference docs:

- `README.md`

## What Was Explicitly Fixed Or Improved

- The default service path no longer hardcodes remote cleanup.
- Logging was made more robust so the binaries do not depend on writable log directories just to start or show `--help`.
- Warm cleanup can now be tested without changing the default desktop path.
- Remote-capable paths exist for both ASR and cleanup through TCP or SSH process mode.
- Identical-input replay is now possible using the saved WAV files.

## What Is Still Incomplete

### 1. The ASR backend is still cold internally

`stt-server` is persistent, but it still shells out to `voxtype` per request. That means:

- the server process is warm
- the ASR backend itself is not necessarily warm

So the repo can now measure whether ASR startup dominates, but it does not yet replace `voxtype` with an embedded or truly persistent model runtime.

### 2. Automatic fan-out during one live hotkey invocation is not implemented

The current comparison model is:

- record once with the hotkey
- save the WAV
- replay that saved WAV through other paths

This was chosen instead of automatic multi-path fan-out during one live shortcut invocation so that:

- text is injected only once
- the live dictation path stays stable
- the same audio can still be compared later

### 3. The recording UX was still under active adjustment

The user temporarily requested:

- press once and record 30 seconds

Then requested:

- listen only while holding `Ctrl+s`

The source currently reflects the latter, but if the installed binary was not refreshed after that last change, live behavior may still differ.

## Commands To Resume Later

### Refresh installed binaries and services

```bash
bash scripts/reinstall_runtime_binaries.sh
```

### View recent captured WAVs

```bash
ls ~/.local/state/stt/captures/
```

### Summarize recorded dictation metrics

```bash
dictation-bench summary
```

### Replay one saved WAV through comparable paths

Example:

```bash
dictation-bench replay \
  --audio-file ~/.local/state/stt/captures/<capture>.wav \
  --cleanup-socket /tmp/stt-cleanup.sock \
  --cleanup-ssh-host chuck@7910 \
  --cleanup-tcp-addr 127.0.0.1:7002 \
  --stt-tcp-addr 127.0.0.1:7001
```

Interpretation:

- local baseline uses the Unix-socket `stt-server` plus local process cleanup
- `--cleanup-socket` compares warm local cleanup
- `--cleanup-ssh-host` compares remote cleanup over SSH process launch
- `--cleanup-tcp-addr` compares remote or forwarded cleanup service
- `--stt-tcp-addr` compares remote or forwarded ASR service

### Cleanup-only comparisons

```bash
dictation-bench cleanup --backend rule-based --mode process
dictation-bench cleanup --backend ollama --mode socket --socket /tmp/stt-cleanup.sock
dictation-bench cleanup --backend ollama --mode tcp --tcp-addr 127.0.0.1:7002
dictation-bench cleanup --backend ollama --mode ssh --ssh-host chuck@7910
```

## Recommended Next Step When Returning To This Work

1. Refresh the installed binaries with `scripts/reinstall_runtime_binaries.sh`.
2. Record several real utterances with the desktop shortcut.
3. Pick a few saved WAVs from `~/.local/state/stt/captures/`.
4. Replay each through:
   - local baseline
   - warm cleanup service
   - remote cleanup path
   - remote ASR path if available
5. Use `dictation-bench summary` and replay output tables to identify:
   - whether ASR or cleanup dominates
   - whether cleanup startup dominates processing
   - whether transport overhead cancels remote GPU gains

## Current Bottom Line

The repo is now in a good state to measure the timing pipeline with identical captured audio.

The main unresolved engineering question is not observability anymore. It is whether the ASR backend should remain a shell-out to `voxtype` or be replaced with a truly warm persistent backend once the collected measurements show where the real cost is.
