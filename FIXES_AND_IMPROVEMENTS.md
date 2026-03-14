# Fixes and Improvements

This file tracks the current notable fixes that matter to the maintained setup.

## Current Working Model

The supported desktop path is:

`Ctrl+S` -> GNOME custom keybinding -> `systemctl --user start stt-dictation-hotkey.service`

That launches:

`dictation-client --injection auto`

The client records, sends audio to `stt-server`, runs cleanup, and injects the cleaned text.

## Important Fixes

### `dictation-client`

- stale lock files no longer wedge the client forever
- SIGINT/SIGTERM now stop recording cleanly so service shutdown can finalize dictation
- audio stop logic is more resilient on Wayland sessions where key state is not observable
- GNOME Wayland injection prefers `eitype`, with `wtype` fallback

### `stt-server`

- startup/test race in the integration test was fixed
- logging is enabled under `~/.local/state/stt/logs/`

### Desktop integration

- the stable launcher path is a GNOME custom keybinding plus a `systemd --user` service
- experimental GNOME extension and `voxtype` daemon control paths are no longer part of the maintained setup

## Verification

Use:

```bash
bash tests/verify_hotkey_service.sh
bash tests/verify_system.sh
```

## Notes

- The current desktop UX is press-to-start and pause-to-stop.
- Strict release-to-stop was explored but is not the maintained path because it was not reliable enough on this GNOME Wayland session.
