# Offline Linux Dictation System with Modular LLM Cleanup

**Implementation Specification for Agent**

---

# 1. Objective

Implement a **fast, offline Linux dictation system** that converts speech to text and inserts the resulting text into the currently focused application (e.g., Vim, terminal prompts, browser text boxes, IDE editors).

The system must prioritize:

1. **Speed and efficiency**
2. **Offline operation**
3. **Rust-native components whenever possible**
4. **Modularity for experimenting with different LLMs for text cleanup**
5. **Usability comparable to modern dictation tools**

The resulting architecture should support:

* **Multiple ASR engines**
* **Optional post-processing via local LLMs**
* **Push-to-talk dictation**
* **Insertion of text into the currently focused application**

The design must allow rapid iteration on both the **speech recognition layer** and the **cleanup model layer** without major changes to the dictation pipeline.

---

# 2. Design Philosophy

The system should follow a **separation-of-concerns architecture**:

```
Speech Capture
      ↓
Speech Recognition (ASR)
      ↓
Optional Cleanup Layer
      ↓
Text Injection into Focused Application
```

The components must remain **loosely coupled** so that:

* ASR engines can be swapped or benchmarked
* cleanup models can be changed independently
* latency-sensitive paths remain fast

This architecture prevents the most common failure mode in dictation tools:

> Tightly coupling transcription and cleanup models, which increases latency and reduces flexibility.

Instead:

* **ASR must optimize for speed and accuracy**
* **Cleanup must optimize for readability and formatting**

---

# 3. High-Level Architecture

## Core pipeline

```
Push-to-talk hotkey
      ↓
Audio capture
      ↓
ASR engine
      ↓
Optional cleanup command
      ↓
Insert text into focused application
```

## Component responsibilities

| Component      | Responsibility                                    |
| -------------- | ------------------------------------------------- |
| Audio Capture  | Record speech after hotkey press                  |
| ASR Engine     | Convert speech to raw text                        |
| Cleanup Layer  | Improve grammar, punctuation, remove filler words |
| Text Injection | Send text to active application                   |

Each component must be **replaceable without affecting the others**.

---

# 4. Platform Assumptions

Target environment:

* **Linux (Fedora preferred)**
* **Wayland preferred**
* Rust toolchain available
* Cargo available
* GPU acceleration optional

The implementation should assume:

* Fedora 41+ compatible system
* Wayland session if possible
* Vulkan / GPU acceleration available but optional

---

# 5. Base Dictation Framework

The system should use **Voxtype** as the base dictation framework.

Reasoning:

* Rust-based implementation
* Linux-native push-to-talk dictation
* Supports multiple ASR engines
* Supports pluggable post-processing commands
* Already solves key UX problems (hotkeys, text insertion)

This avoids rebuilding the dictation layer while allowing experimentation in the ASR and cleanup layers.

---

# 6. ASR Engine Strategy

Three ASR engines should be supported and evaluated.

## Engine priority order

1. **Parakeet**
2. **Moonshine**
3. **Whisper**

### Why this order

| Engine    | Strength                    |
| --------- | --------------------------- |
| Parakeet  | Fast English transcription  |
| Moonshine | Ultra-low latency streaming |
| Whisper   | Accuracy baseline           |

### Intended evaluation approach

The system should allow switching ASR engines easily in configuration.

Example conceptual configuration:

```
engine = "parakeet"
```

or

```
engine = "moonshine"
```

or

```
engine = "whisper"
```

The implementation must allow testing each engine without changing other components.

---

# 7. Cleanup Layer Strategy

The cleanup stage is optional but important.

Cleanup improves the usability of dictation by:

* removing filler words
* fixing capitalization
* adding punctuation
* correcting grammar

Example transformation:

Raw ASR output:

```
um yeah so basically we probably need to restart the podman service
```

Cleaned output:

```
We probably need to restart the Podman service.
```

---

# 8. Cleanup Architecture

Cleanup must be implemented as an **external command pipeline**.

```
raw transcription
      ↓
stdin
cleanup command
      ↓
stdout
final text
```

This design allows the system to experiment with:

* different LLMs
* different prompts
* rule-based cleanup
* hybrid approaches

The dictation system should **not depend on a specific LLM implementation**.

---

# 9. Cleanup Backends to Support

The system should support multiple cleanup backends.

## Backend 1 — Ollama

Pros:

* Easy model switching
* Simple CLI interface
* Fast iteration

Example conceptual pipeline:

```
echo "$TEXT" | ollama run phi3
```

Example cleanup prompt:

```
Rewrite the following speech transcription.

Remove filler words like "um" or "uh".
Fix grammar and punctuation.
Preserve the meaning.

Text:
{transcription}
```

---

## Backend 2 — llama.cpp

Pros:

* Lightweight
* Fully local
* Efficient

Example conceptual command:

```
cleanup-llm < raw_text
```

---

## Backend 3 — rule-based cleanup

Some cleanup can be done without LLMs.

Examples:

* filler word removal
* capitalization
* whitespace normalization

Example concept:

```
sed + regex cleanup
```

This provides a **fast fallback mode**.

---

# 10. Cleanup Performance Strategy

Cleanup should **not significantly increase latency**.

Two recommended patterns:

### Pattern A — always-on lightweight cleanup

Use:

* small model
* rule-based processing

This is fast and improves readability.

### Pattern B — optional heavy cleanup

Use a larger LLM only when explicitly requested.

Example workflow:

```
dictate → raw text appears quickly
press "cleanup hotkey" → stronger cleanup
```

This preserves responsiveness.

---

# 11. Profiles

The system should support **cleanup profiles**.

Different contexts require different cleanup behavior.

Example profiles:

| Profile   | Purpose                      |
| --------- | ---------------------------- |
| default   | minimal cleanup              |
| notes     | stronger cleanup             |
| email     | strong grammar correction    |
| code      | minimal rewriting            |
| vim prose | punctuation + filler cleanup |

Profiles should change:

* cleanup prompts
* cleanup model
* rule sets

---

# 12. Benchmark Plan

The agent must implement a simple benchmarking workflow.

### Test phrase categories

Use consistent phrases for all engines.

Example set:

```
create a new cargo workspace for the project
add a btree map from string to vec of usize
run sudo systemctl restart podman
this function should return result angle bracket t comma e angle bracket
open parenthesis ampersand self close parenthesis arrow impl iterator
```

### Metrics

Record:

| Metric           | Description                                |
| ---------------- | ------------------------------------------ |
| Latency          | time from hotkey release to text insertion |
| Accuracy         | correctness of transcription               |
| Cleanup overhead | time added by cleanup stage                |

---

# 13. Recommended Initial Configuration

### Phase 1

```
ASR engine: Parakeet
GPU: disabled
Cleanup: disabled
```

Goal:

Establish raw dictation baseline.

---

### Phase 2

```
ASR engine: Parakeet
GPU: enabled
Cleanup: lightweight Ollama prompt
```

Goal:

Measure cleanup overhead.

---

### Phase 3

```
ASR engine: Moonshine
GPU: enabled
Cleanup: same prompt
```

Goal:

Compare latency vs Parakeet.

---

### Phase 4

```
ASR engine: Whisper
Cleanup: same prompt
```

Goal:

Establish accuracy baseline.

---

# 14. Example Pipeline (Conceptual)

Example conceptual execution:

```
Hotkey pressed
      ↓
Start recording
      ↓
User speaks
      ↓
Hotkey released
      ↓
Run ASR engine
      ↓
Optional cleanup
      ↓
Insert text into active application
```

Example pseudo implementation intent:

```
audio → asr_engine → text
text → cleanup_command → final_text
final_text → type_into_active_window
```

---

# 15. Example Cleanup Script (Illustrative)

This code demonstrates the intended behavior of the cleanup layer.

This is **not a required implementation**, but illustrates the intended interface.

Example concept:

```bash
#!/usr/bin/env bash

TEXT=$(cat)

PROMPT="
Rewrite the following speech transcription.

Remove filler words.
Fix punctuation and grammar.
Preserve meaning.

Text:
$TEXT
"

echo "$PROMPT" | ollama run phi3
```

This demonstrates:

* stdin input
* stdout output
* easy model swapping

---

# 16. Future Extensions

Possible future improvements:

* streaming ASR
* Rust-native dictation frontend
* model-specific cleanup prompts
* domain-specific dictation modes
* speech command system

---

# 17. Final Implementation Goal

The system should provide:

* **fast offline dictation**
* **modular architecture**
* **LLM experimentation capability**
* **Rust-first components**
* **Linux-native usability**

The final user experience should feel similar to modern dictation tools while remaining:

* local
* flexible
* developer-controlled.

---

**Agent Instruction**

Implement the architecture described above with careful attention to:

* modularity
* performance
* maintainability
* ability to experiment with multiple ASR engines and cleanup models.

