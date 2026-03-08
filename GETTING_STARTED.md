# Getting Started with STT Dictation System

## ✅ Ready to Use NOW - No Setup Required!

Your system is fully functional. Just press **Ctrl+S** and start speaking.

---

## How to Use

### **Standard Usage: Press Ctrl+S**

1. **Press Ctrl+S** to start recording
2. **Speak naturally** - the system listens for your voice
3. **Pause for ~1 second** - recording stops automatically
4. 🎉 **Text appears** in your active window (Vim, browser, terminal, etc.)

That's it! No setup needed.

---

## How It Works

The system uses **Voice Activity Detection (VAD)** - it listens for when you stop speaking:

```
Ctrl+S → [You speak] → [Pause 0.8s] → Auto-stop → Transcribe → Text injected
```

**No permission changes required!** This works for any user on any Linux system.

---

## Quick Test

### Test 1: See it in action
```bash
# Open a text editor first, then:
dictation-client --injection auto

# Speak: "Hello world"
# Wait for auto-stop (after 0.8s silence)
# Text should appear in your editor
```

### Test 2: Watch the logs
```bash
# Terminal 1: Watch logs
tail -f ~/.local/state/stt/logs/dictation-client.log

# Terminal 2: Run dictation
dictation-client --injection auto
# Speak something
```

You'll see:
```
Speech detected at 250ms
Silence detected for 800ms. Stopping recording at 3400ms
```

### Test 3: Use Escape key fallback
```bash
dictation-client --injection auto
# Speak something (don't wait for auto-stop)
# Press Escape to manually stop recording
```

---

## Features

| Feature | Status | Notes |
|---------|--------|-------|
| Voice Activity Detection | ✅ | Detects speech & silence automatically |
| Ctrl+S Hotkey | ✅ | Configured in GNOME |
| Auto-stop on silence | ✅ | Waits 0.8s silence |
| Escape key manual stop | ✅ | Press Escape to force stop |
| Cleanup (grammar) | ✅ | Removes "um", "uh", fixes punctuation |
| Text injection | ✅ | Works in Vim, browser, terminal, IDE |
| Background service | ✅ | stt-server runs automatically |
| Logging | ✅ | Check `~/.local/state/stt/logs/` |

---

## Real-World Examples

### **Example 1: Vim**
```vim
:q  " Press Ctrl+S here instead to dictate
hello world  " ← Appears automatically after pause
```

### **Example 2: Browser Search**
```
Google search box → Click → Ctrl+S → Dictate → Auto-stops → Results appear
```

### **Example 3: Email**
```
Gmail compose → Click body → Ctrl+S → Dictate email body → Auto-stops
```

### **Example 4: Code Comments**
```python
def my_function():
    Ctrl+S → "add all positive integers from list" → Auto-stops
    # Add all positive integers from list
    return sum(x for x in my_list if x > 0)
```

---

## Troubleshooting

### "Ctrl+S doesn't work"

**Check 1: Is stt-server running?**
```bash
systemctl --user status stt-server
# Should show: active (running)
```

**Check 2: Is GNOME hotkey configured?**
```bash
gsettings get org.gnome.settings-daemon.plugins.media-keys.custom-keybinding:/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/dictation/ binding
# Should show: '<Ctrl>s'
```

**Check 3: Test manually**
```bash
dictation-client --injection auto
# If this works, Ctrl+S should too
```

### "Text doesn't appear"

**Check audio injection tools:**
```bash
which wtype eitype wl-copy
# All should be found
```

**Check the logs:**
```bash
tail ~/.local/state/stt/logs/dictation-client.log
# Look for error messages
```

**Try manual injection:**
```bash
# In active terminal window, run:
echo "test" | wtype
# If "test" appears, injection works
```

### "VAD doesn't detect my speech"

**Solution 1: Speak louder**
- Increase microphone volume
- Speak clearly and directly at microphone

**Solution 2: Use Escape key**
```bash
dictation-client --injection auto
# Speak (VAD might miss quiet speech)
# Press Escape to force-stop manually
```

**Solution 3: Check microphone**
```bash
arecord -l  # List audio devices
arecord -d 5 /tmp/test.wav  # Record 5 seconds
```

### "Recording cuts off too early"

The system waits 0.8 seconds of silence before stopping. Make sure you:
- Pause fully between sentences
- Allow 1+ second pause at end

---

## Advanced Options

### **Different profiles/modes:**
```bash
# Fast mode (Moonshine engine)
dictation-client --engine moonshine --injection auto

# Balanced mode (Whisper - default)
dictation-client --engine whisper --injection auto

# No cleanup (raw ASR output)
dictation-client --cleanup-backend rule-based --injection auto
```

### **Vim/Neovim RPC mode** (lowest latency)
```bash
NVIM_LISTEN_ADDRESS=/tmp/nvim.sock dictation-client --injection vim
# Inserts text directly into Neovim buffer, no window manager overhead
```

---

## System Status

```
✓ stt-server     Running (background daemon)
✓ cleanup-layer  Installed & working
✓ dictation-client Installed & working
✓ Hotkey         Ctrl+S configured
✓ VAD            Enabled (speech detection)
✓ Logging        Enabled
```

---

## How It All Works Together

```
┌─────────────────────────────────────────────────────┐
│                  Your Computer                      │
├─────────────────────────────────────────────────────┤
│                                                     │
│  You press Ctrl+S                                  │
│  ↓                                                  │
│  GNOME intercepts (hotkey handler)                 │
│  ↓                                                  │
│  Runs: dictation-client --injection auto           │
│  ├─ Listens to microphone                          │
│  ├─ Uses VAD to detect speech/silence              │
│  ├─ Sends audio to stt-server (Unix socket)        │
│  │  ├─ stt-server calls voxtype                    │
│  │  ├─ voxtype uses Whisper ASR                    │
│  │  └─ Returns: "hello world"                      │
│  ├─ Pipes through cleanup-layer                    │
│  │  ├─ Removes fillers ("um", "uh")                │
│  │  ├─ Fixes punctuation                           │
│  │  └─ Returns: "Hello world."                     │
│  ├─ Uses wtype to inject text into window          │
│  └─ Text appears in active application             │
│                                                     │
│  Total latency: ~1.7 seconds                       │
│  (Mostly from Whisper model processing)            │
│                                                     │
└─────────────────────────────────────────────────────┘
```

---

## Next Steps

1. **Try it now:**
   ```bash
   dictation-client --injection auto
   # Speak: "test one two three"
   # Wait for stop
   # Text appears!
   ```

2. **Use with Ctrl+S:**
   - Press Ctrl+S in any app
   - Dictate
   - Release or pause (auto-stops)
   - Enjoy! 🎤

3. **Check logs for debugging:**
   ```bash
   tail -f ~/.local/state/stt/logs/dictation-client.log
   ```

---

## That's It!

No sudo, no permission changes, no complex setup.

**Just press Ctrl+S and speak. Enjoy! 🚀**
