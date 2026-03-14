# Repository Layout

This repository is a Rust workspace for the local dictation pipeline plus a small set of setup and verification assets.

## Workspace crates

- `dictation-client/`
  Captures microphone audio, sends it to the ASR server, runs cleanup, and injects text into the active application.

- `stt-server/`
  Provides the local Unix-socket ASR service used by the client.

- `cleanup-layer/`
  Post-processes raw transcription output into cleaner text.

- `dictation-bench/`
  Benchmark and evaluation tooling for ASR and cleanup behavior.

## Support directories

- `config/`
  User service unit files for `stt-server` and the hotkey-triggered dictation launcher.

- `scripts/`
  Setup and installation scripts for the supported desktop path.

- `tests/`
  Shell-based verification scripts and shared test assets.

- `docs/`
  Project documentation, grouped by purpose:
  - `guides/` for practical setup and usage docs
  - `design/` for architecture and extension notes
  - `notes/` for implementation and planning references

## Main entrypoints

- `README.md`
  High-level project entrypoint and usage overview.

- `scripts/setup_stt_pipeline.sh`
  Main setup path for the supported Fedora GNOME environment.

- `tests/verify_hotkey_service.sh`
  Focused verification of the GNOME hotkey launch path.

- `tests/verify_system.sh`
  Broader system verification for the maintained setup.

## Supported path

The maintained desktop flow is:

`Ctrl+S` -> GNOME custom keybinding -> `systemctl --user start stt-dictation-hotkey.service` -> `dictation-client` -> `stt-server` -> `cleanup-layer`
