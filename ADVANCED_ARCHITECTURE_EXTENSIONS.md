# ADVANCED_ARCHITECTURE_EXTENSIONS.md
Offline Linux Dictation System — Advanced Architecture Extensions

Agent Instruction:
Implement the architectural extensions described in this document. These extensions build on the existing implementation and improve latency, usability, and long-term extensibility of the dictation system.

These changes should **not break the existing architecture**. They should be implemented as **incremental enhancements** that improve performance and developer control.

The system must remain:

- Fully offline
- Linux-native
- Rust-first
- Modular
- Compatible with the existing Voxtype + cleanup-layer architecture

---

# Overview

The current system architecture is:

ASR (Voxtype) → cleanup-layer → injection into active application

This works well but can be improved significantly.

Three advanced improvements should be implemented:

1. **Streaming / Incremental Transcription Path**
2. **Ultra-Low-Latency Vim Integration**
3. **Local ASR Service Mode**

Each enhancement improves a different part of the system:

| Enhancement | Improves |
|---|---|
Streaming ASR | latency |
Vim direct integration | editing experience |
ASR service mode | scalability and flexibility |

The agent should implement all three improvements in a modular way.

---

# 1. Streaming / Incremental Transcription Path

## Purpose

The current system processes speech **only after the user releases the push-to-talk key**.

This creates latency:

User speaks → release hotkey → ASR starts → text appears.

Modern speech systems instead perform **incremental transcription while speech is still occurring**.

Benefits:

- dramatically lower perceived latency
- smoother dictation
- improved responsiveness

---

## Desired Architecture

Current model:

```

record speech
→ ASR
→ cleanup
→ insert text

```

Streaming model:

```

audio stream
→ incremental ASR
→ partial hypotheses
→ commit final text on endpoint

```

The ASR engine should process audio **continuously during dictation**, rather than waiting for a full audio segment.

---

## Implementation Strategy

This should be implemented as a **separate optional pipeline**.

Suggested approach:

```

mic input
→ voice activity detection (VAD)
→ streaming ASR
→ final segment commit
→ cleanup layer
→ text injection

```

Important components:

- microphone stream
- voice activity detection
- incremental ASR decoding
- segment commit logic

---

## Recommended Libraries / Engines

Preferred ASR engines for streaming mode:

| Engine | Reason |
|---|---|
Moonshine | optimized for streaming ASR |
Parakeet | fast inference |
Whisper.cpp stream mode | fallback baseline |

The agent should ensure the streaming architecture supports **switchable engines**.

---

## Voice Activity Detection

Voice Activity Detection (VAD) should determine:

- speech start
- speech end

Recommended implementation options:

- WebRTC VAD
- Silero VAD
- ONNX VAD models

Pseudo-flow:

```

audio stream
→ VAD
if speech detected
append audio buffer
if silence threshold exceeded
finalize segment

```

---

# 2. Ultra-Low-Latency Vim Integration

## Purpose

Vim users benefit from **direct editor integration** rather than generic text injection.

Generic injection tools (wtype / xdotool) work but introduce:

- additional latency
- potential focus issues
- awkward behavior in insert mode

Instead, the dictation system should support **native Vim integration**.

---

## Desired Behavior

When dictating inside Vim:

- text should appear instantly
- no external injection tools required
- dictation works directly inside insert mode

---

## Implementation Approach

Use Vim's client interface.

Recommended options:

| Method | Mechanism |
|---|---|
Neovim RPC | nvim --server |
Vim remote-send | --servername |
Unix socket | nvim socket |

Example architecture:

```

dictation system
→ send text via RPC
→ Vim inserts text directly

```

---

## Example Concept (Neovim)

Example concept:

```

nvim --server /tmp/nvim.sock --remote-send "iHello world"

````

The agent should implement a **Vim backend mode** that:

1. Detects active Vim instance
2. Sends text via RPC
3. Falls back to normal injection if unavailable

---

## Configuration Option

Example configuration:

```toml
[injection]
mode = "auto"
````

Options:

| Mode    | Behavior           |
| ------- | ------------------ |
| auto    | detect environment |
| vim     | force Vim RPC      |
| wayland | use wtype          |
| x11     | use xdotool        |

---

# 3. Local ASR Service Mode

## Purpose

Currently Voxtype runs the ASR engine inside the dictation process.

This limits flexibility.

Instead, a **local ASR service** should be supported.

Benefits:

* reuse ASR across multiple applications
* easier experimentation with engines
* easier benchmarking
* cleaner architecture

---

## Desired Architecture

```
dictation client
→ local ASR service
→ transcript
→ cleanup layer
→ injection
```

The ASR service should expose a **simple local API**.

---

## API Design

The API should be extremely simple.

Example request:

```
POST /transcribe
audio: binary
engine: parakeet
```

Example response:

```
{
  "text": "restart the podman service"
}
```

The API should run **only on localhost**.

---

## Transport Options

Preferred transports:

| Transport      | Pros              |
| -------------- | ----------------- |
| Unix socket    | fastest           |
| HTTP localhost | easiest           |
| gRPC           | optional advanced |

The agent should implement **Unix socket first**.

---

## Service Implementation

The ASR service can be implemented as a separate Rust binary:

```
stt-server
```

Responsibilities:

* load ASR models
* accept audio
* return transcripts

Benefits:

* ASR models loaded once
* faster inference
* reusable across tools

---

# 4. Optional: Dictation Mode Improvements

These are smaller improvements that greatly enhance usability.

---

## Mode-aware Dictation

Different contexts require different cleanup behavior.

Example modes:

| Mode     | Behavior               |
| -------- | ---------------------- |
| code     | minimal rewriting      |
| notes    | moderate cleanup       |
| email    | strong grammar cleanup |
| terminal | minimal formatting     |

These modes should control:

* cleanup prompts
* cleanup backend
* punctuation rules

---

## Hotkey Profiles

Allow different hotkeys for different dictation styles.

Example:

| Hotkey             | Mode           |
| ------------------ | -------------- |
| ScrollLock         | default        |
| ScrollLock + Shift | email cleanup  |
| ScrollLock + Alt   | code dictation |

---

# 5. Latency Targets

The system should aim for:

| Stage   | Target   |
| ------- | -------- |
| ASR     | < 400 ms |
| cleanup | < 200 ms |
| total   | < 700 ms |

Streaming mode should aim for:

```
<200ms perceived latency
```

If cleanup exceeds budget, fallback to rule-based cleanup.

---

# 6. Observability

The system must expose performance metrics.

Log:

* ASR latency
* cleanup latency
* injection latency

Example log:

```
asr=320ms cleanup=80ms injection=5ms total=405ms
```

Logs should be written to:

```
~/.local/state/stt/logs/
```

---

# 7. Final Architecture

After all extensions are implemented the architecture should look like:

```
Microphone
    ↓
Streaming audio pipeline
    ↓
Voice activity detection
    ↓
ASR engine
    ↓
Cleanup layer
    ↓
Injection backend
    ↓
Active application
```

Possible injection backends:

* Vim RPC
* Wayland wtype
* X11 xdotool

---

# Expected Result

After these extensions the dictation system will provide:

* extremely fast dictation
* modular architecture
* powerful cleanup pipeline
* Vim-native editing support
* reusable ASR infrastructure

The system should remain:

* offline
* Rust-first
* Linux-native
* modular and extensible.

```
```

