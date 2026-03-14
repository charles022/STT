#!/bin/bash
set -euo pipefail

# Helper script to deploy the STT cleanup layer to a remote server.
# Usage: ./scripts/deploy_remote_cleanup.sh <user@host>

if [ "$#" -ne 1 ]; then
    echo "Usage: $0 <user@host>"
    exit 1
fi

REMOTE_HOST=$1

echo "--- Building cleanup-layer in release mode ---"
cargo build -p cleanup-layer --release

echo "--- Creating remote directory structure ---"
ssh "$REMOTE_HOST" "mkdir -p ~/.config/stt/prompts ~/.local/bin"

echo "--- Copying binary to remote server ---"
scp target/release/cleanup-layer "$REMOTE_HOST:~/.local/bin/"

echo "--- Copying prompts to remote server ---"
scp -r ~/.config/stt/prompts/* "$REMOTE_HOST:~/.config/stt/prompts/"

echo "--- Updating remote PATH if necessary ---"
ssh "$REMOTE_HOST" "grep -q '.local/bin' ~/.bashrc || echo 'export PATH=\$PATH:\$HOME/.local/bin' >> ~/.bashrc"

echo "Done! You can now use the remote cleanup layer with:"
echo "dictation-client --cleanup-ssh-host $REMOTE_HOST --cleanup-backend ollama"
echo ""
echo "Note: Ensure 'ollama' or your chosen LLM backend is installed and configured on the remote server."
