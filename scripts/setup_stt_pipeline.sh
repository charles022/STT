#!/bin/bash
set -e

echo "========================================"
echo " Offline Linux Dictation System Setup "
echo "========================================"

# --- 1. Install System Dependencies ---
echo "[1/7] Installing System Dependencies (Wayland/Alsa)..."
sudo dnf install -y wtype wl-clipboard alsa-lib-devel

# --- 2. Install Voxtype & Models ---
echo "[2/7] Installing Voxtype ASR Engine..."
RPM_URL="$(
  curl -s https://api.github.com/repos/peteonrails/voxtype/releases/latest \
  | jq -r '.assets[] | select(.name | endswith(".rpm")) | .browser_download_url'
)"
curl -LO "$RPM_URL"
sudo dnf install -y ./$(basename "$RPM_URL")
rm ./$(basename "$RPM_URL")

echo "Downloading Voxtype AI models..."
voxtype setup --download

# --- 3. Build & Install Rust Advanced Pipeline Components ---
echo "[3/7] Building and installing advanced Rust components..."
# Ensure we are in the STT project root to install the workspace binaries
cd "$(dirname "$0")/.."
cargo install --path cleanup-layer
cargo install --path dictation-bench
cargo install --path stt-server
cargo install --path dictation-client

# --- 4. Configure Prompts ---
echo "[4/7] Creating cleanup prompts..."
mkdir -p ~/.config/stt/prompts

cat << 'EOF' > ~/.config/stt/prompts/default.txt
Clean up this speech transcription.

Remove filler words.
Fix punctuation.
Preserve meaning.
EOF

cat << 'EOF' > ~/.config/stt/prompts/notes.txt
Rewrite the following speech transcription into clear, concise notes.
Remove filler words and fix grammar.
EOF

cat << 'EOF' > ~/.config/stt/prompts/email.txt
Rewrite the following speech transcription into a clear, professional email.
Fix all grammar and structural issues.
EOF

cat << 'EOF' > ~/.config/stt/prompts/code.txt
Rewrite the following speech transcription maintaining technical terms exactly.
Minimal rewriting, keep punctuation appropriate for code context.
EOF

# --- 5. Configure Profiles ---
echo "[5/7] Creating system profiles..."
cat << 'EOF' > ~/.config/stt/config.toml
# System config for STT pipeline profiles

[profiles]

[profiles.fast]
engine = "moonshine"
cleanup_backend = "rule-based"
profile = "default"

[profiles.balanced]
engine = "parakeet"
cleanup_backend = "rule-based"
profile = "default"

[profiles.accurate]
engine = "whisper"
cleanup_backend = "ollama"
profile = "default"
EOF

# Disable Voxtype's built-in evdev hotkey because we use GNOME compositor keybindings
sed -i 's/# enabled = true/enabled = false/' ~/.config/voxtype/config.toml

# --- 6. Set up Systemd Service (for stt-server backend) ---
echo "[6/7] Setting up Systemd background service for ASR Server..."
mkdir -p ~/.config/systemd/user ~/.local/state/stt/logs

cat << 'EOF' > ~/.config/systemd/user/stt-server.service
[Unit]
Description=STT Server (Local ASR daemon)
After=network.target

[Service]
Type=simple
Environment="PATH=/home/%u/.cargo/bin:/usr/local/bin:/usr/bin:/bin"
Environment="XDG_CONFIG_HOME=/home/%u/.config"
Environment="XDG_STATE_HOME=/home/%u/.local/state"

ExecStart=/home/%u/.cargo/bin/stt-server
Restart=on-failure
RestartSec=5

StandardOutput=journal
StandardError=journal

[Install]
WantedBy=default.target
EOF

systemctl --user daemon-reload
systemctl --user enable --now stt-server.service

# --- 7. Configure GNOME Keyboard Shortcut ---
echo "[7/7] Configuring GNOME Keyboard shortcut (Ctrl+s)..."

# Ensure the GNOME GUI checks pass
if [[ "$XDG_CURRENT_DESKTOP" == *"GNOME"* || "$XDG_CURRENT_DESKTOP" == *"gnome"* ]]; then
    # Fetch existing bindings to append safely
    existing_bindings=$(gsettings get org.gnome.settings-daemon.plugins.media-keys custom-keybindings)
    
    # Check if dictation is already in the array to avoid duplication
    if [[ "$existing_bindings" != *"/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/dictation/"* ]]; then
        if [ "$existing_bindings" = "@as []" ]; then
            new_bindings="['/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/dictation/']"
        else
            # Remove trailing bracket and append
            new_bindings="${existing_bindings%]*}, '/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/dictation/']"
        fi
        gsettings set org.gnome.settings-daemon.plugins.media-keys custom-keybindings "$new_bindings"
    fi

    gsettings set org.gnome.settings-daemon.plugins.media-keys.custom-keybinding:/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/dictation/ name 'Dictation'
    gsettings set org.gnome.settings-daemon.plugins.media-keys.custom-keybinding:/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/dictation/ command "$HOME/.cargo/bin/dictation-client --injection auto"
    gsettings set org.gnome.settings-daemon.plugins.media-keys.custom-keybinding:/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/dictation/ binding '<Ctrl>s'
    echo "Keyboard shortcut successfully mapped to Ctrl+s."
else
    echo "Not running in GNOME. Skipping GNOME shortcut creation."
    echo "Please manually map your compositor's hotkey to run: $HOME/.cargo/bin/dictation-client --injection auto"
fi

echo "========================================"
echo " Setup Complete! "
echo "========================================"
echo "Try dictating right now by pressing Ctrl+s!"
