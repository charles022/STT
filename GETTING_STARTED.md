# Getting Started with STT Dictation System

## Current Status: Almost Ready! 🚀

Your system is working, but you need one more step to enable proper push-to-talk functionality.

---

## What's Required

Your user account is **NOT** in the `input` group, which blocks push-to-talk key detection.

**Current fallback behavior:**
- When you press Ctrl+S, the system will record for **3 seconds**
- This works, but isn't ideal for variable-length speech
- You'll have to stay silent for the full 3 seconds

**Proper behavior (with input group):**
- Press and **hold** Ctrl+S to record
- **Release** Ctrl+S to stop recording immediately
- Works for any length of speech

---

## Fix It (Choose One)

### **Option A: Enable Proper Push-to-Talk (Recommended)**

Run this command:
```bash
sudo usermod -a -G input $USER
```

Then do ONE of:
- **Log out and back in**, OR
- Run `newgrp input`, OR
- Restart your computer

That's it! Then Ctrl+S will work perfectly.

---

### **Option B: Use Current Fallback (No sudo needed)**

Your system works right now without the `input` group:
1. Press Ctrl+S
2. Speak for up to 3 seconds
3. Release Ctrl+S (or wait for auto-stop)
4. Text appears

This is functional but less convenient than proper push-to-talk.

---

## Test It Now

### **Quick Test:**

```bash
# Watch the logs to see what's happening
tail -f ~/.local/state/stt/logs/dictation-client.log &

# Then in another terminal, manually run dictation-client
dictation-client --injection auto
```

You should see:
```
Key detection unavailable (no input group?). Using fallback: recording for 3 seconds...
```

This confirms the fallback is working!

### **Full End-to-End Test:**

If you have a working audio device, try actually dictating:
```bash
dictation-client --injection auto
# Speak something like: "hello world"
# Wait 3 seconds or press Ctrl+C
# Check your terminal/text editor - text should appear
```

---

## How It Works (Architecture)

```
Your Press → GNOME Hotkey (Ctrl+S) → dictation-client
                                            ↓
                                    (Records audio for 3s)
                                    (or until key released)
                                            ↓
                                    stt-server daemon
                                    /tmp/stt-server.sock
                                            ↓
                                    voxtype (Whisper ASR)
                                            ↓
                                    cleanup-layer (grammar)
                                            ↓
                                    wtype (inject to window)
                                            ↓
                                    Text appears! ✨
```

---

## Troubleshooting

### "Ctrl+S doesn't do anything"

Check if the hotkey is registered:
```bash
gsettings get org.gnome.settings-daemon.plugins.media-keys.custom-keybinding:/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/dictation/ binding
# Should output: '<Ctrl>s'
```

Check if stt-server is running:
```bash
systemctl --user status stt-server
# Should show: active (running)
```

Check the logs:
```bash
tail -f ~/.local/state/stt/logs/dictation-client.log
# Then press Ctrl+S and watch for errors
```

### "Text doesn't appear anywhere"

Check if text injection tools are available:
```bash
which wtype eitype wl-copy
# All should be found
```

Try manually:
```bash
echo "test text" | wtype  # Type into active window
# Or: echo "test text" | wl-copy  # Copy to clipboard
```

### "Recording works but transcription is wrong"

Check if voxtype can transcribe:
```bash
voxtype transcribe tests/test_silence.wav
```

Check stt-server logs:
```bash
tail -f ~/.local/state/stt/logs/stt-server.log
```

---

## Verify Everything Is Working

Run this to test all components:

```bash
bash tests/verify_system.sh
```

All checks should pass:
- ✓ stt-server running
- ✓ cleanup-layer in PATH
- ✓ Audio files available
- ✓ Configuration directories exist

---

## Next Steps

### **Recommended:**
1. **Add yourself to input group** (see "Option A" above)
2. Press Ctrl+S and dictate naturally
3. Enjoy hands-free typing! 🎤

### **Alternative:**
1. Use the 3-second fallback mode as-is
2. Speak quickly and clearly
3. Wait for auto-stop

---

## System Details

| Component | Status | Location |
|-----------|--------|----------|
| stt-server | ✓ Running | /home/chuck/.cargo/bin/stt-server |
| dictation-client | ✓ Installed | /home/chuck/.cargo/bin/dictation-client |
| cleanup-layer | ✓ Installed | /home/chuck/.cargo/bin/cleanup-layer |
| GNOME Hotkey | ✓ Configured | Ctrl+S → dictation-client |
| Socket | ✓ Active | /tmp/stt-server.sock |
| Logs | ✓ Writing | ~/.local/state/stt/logs/ |

---

## Support

If something isn't working, provide this info:

```bash
# Your group membership
id

# stt-server status
systemctl --user status stt-server

# Recent logs
tail -20 ~/.local/state/stt/logs/*.log

# Test audio device
arecord -l

# Test a component
echo "test" | cleanup-layer --backend rule-based
```

---

**You're 99% there!** 🎉

Just add yourself to the `input` group and press Ctrl+S to dictate.
