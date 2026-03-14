# Getting Started with the STT Dictation System

## Ready to Use

On this GNOME setup, the live path is:

`Ctrl+S` -> `systemctl --user start stt-dictation-hotkey.service` -> `dictation-client --injection auto`

Usage is:

1. Focus a normal text field.
2. Press `Ctrl+S`.
3. Speak naturally.
4. Pause briefly to let recording stop automatically.
5. Cleaned text is injected at the cursor.

This is currently press-to-start with pause-to-stop. It is not strict release-to-stop.

## Quick Checks

Check the backend service:

```bash
systemctl --user status stt-server
```

Check the GNOME hotkey binding:

```bash
gsettings list-recursively \
  org.gnome.settings-daemon.plugins.media-keys.custom-keybinding:/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/stt-dictation/
```

You should see:

- `binding '<Ctrl>s'`
- `command 'systemctl --user start stt-dictation-hotkey.service'`

Check the hotkey launcher path end to end:

```bash
bash tests/verify_hotkey_service.sh
```

Run the broader system verification:

```bash
bash tests/verify_system.sh
```

## Manual Testing

Start dictation without the GNOME shortcut:

```bash
systemctl --user start stt-dictation-hotkey.service
```

Watch dictation logs:

```bash
tail -f ~/.local/state/stt/logs/dictation-client.log.*
```

Watch backend logs:

```bash
tail -f ~/.local/state/stt/logs/stt-server.log.*
```

## Troubleshooting

### `Ctrl+S` does nothing

Verify the custom keybinding exists:

```bash
gsettings get org.gnome.settings-daemon.plugins.media-keys custom-keybindings
```

Verify the launcher service is installed:

```bash
systemctl --user cat stt-dictation-hotkey.service
```

Try launching the same path manually:

```bash
systemctl --user start stt-dictation-hotkey.service
```

### Recording starts but text never appears

Check recent dictation logs:

```bash
tail -n 50 ~/.local/state/stt/logs/dictation-client.log.*
```

Look for:

- `Starting audio capture...`
- `Dictation pipeline finished`
- `Injected: ...`

If audio and transcription work but injection fails, verify the local typing tools are present:

```bash
which eitype wtype
```

On GNOME Wayland, `eitype` is the preferred injection path. `wtype` is kept as a fallback.

### Recording does not stop

This setup primarily stops on trailing silence. Pause clearly for about a second after speaking.

If needed, inspect the live journal for the hotkey-triggered service:

```bash
journalctl --user -u stt-dictation-hotkey.service --since '5 minutes ago' --no-pager
```

## Architecture

The maintained flow is:

```text
Ctrl+S
  -> GNOME custom keybinding
  -> systemd --user start stt-dictation-hotkey.service
  -> dictation-client
  -> stt-server
  -> cleanup-layer
  -> eitype / wtype injection
```

`stt-server` still uses `voxtype` for ASR. The hotkey and cursor-injection path no longer depends on the old GNOME extension or `voxtype` daemon bridge.

## Notes

- The working setup is GNOME-specific because the hotkey is configured through GNOME custom keybindings.
- `stt-dictation-hotkey.service` is a user service, not a system service.
- The live injection path avoids the clipboard unless every direct injection method fails.
