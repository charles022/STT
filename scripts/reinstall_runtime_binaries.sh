#!/usr/bin/env bash
set -euo pipefail

cargo install --path cleanup-layer --force
cargo install --path dictation-bench --force
cargo install --path stt-server --force
cargo install --path dictation-client --force

mkdir -p ~/.config/systemd/user
cp config/stt-server.service ~/.config/systemd/user/stt-server.service
cp config/cleanup-layer.service ~/.config/systemd/user/cleanup-layer.service
cp config/stt-dictation-hotkey.service ~/.config/systemd/user/stt-dictation-hotkey.service

systemctl --user daemon-reload
systemctl --user restart stt-server.service
systemctl --user restart cleanup-layer.service
