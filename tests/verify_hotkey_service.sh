#!/bin/bash
set -euo pipefail

SERVICE=stt-dictation-hotkey.service
KEY_PATH="/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/stt-dictation/"
EXPECTED_COMMAND="systemctl --user start ${SERVICE}"
EXPECTED_BINDING="<Ctrl>s"

echo "======================================"
echo "  STT Hotkey Verification"
echo "======================================"

echo "1. Checking installed user service..."
if systemctl --user cat "${SERVICE}" >/dev/null 2>&1; then
    echo "   ✓ ${SERVICE} is installed"
else
    echo "   ✗ ${SERVICE} is not installed"
    exit 1
fi

echo
echo "2. Checking GNOME Ctrl+S binding..."
BINDINGS=$(gsettings get org.gnome.settings-daemon.plugins.media-keys custom-keybindings)
if [[ "${BINDINGS}" == *"${KEY_PATH}"* ]]; then
    echo "   ✓ custom keybinding path is registered"
else
    echo "   ✗ custom keybinding path is missing"
    exit 1
fi

ACTUAL_COMMAND=$(gsettings get "org.gnome.settings-daemon.plugins.media-keys.custom-keybinding:${KEY_PATH}" command | tr -d "'")
ACTUAL_BINDING=$(gsettings get "org.gnome.settings-daemon.plugins.media-keys.custom-keybinding:${KEY_PATH}" binding | tr -d "'")

if [[ "${ACTUAL_COMMAND}" == "${EXPECTED_COMMAND}" ]]; then
    echo "   ✓ keybinding command matches ${EXPECTED_COMMAND}"
else
    echo "   ✗ keybinding command mismatch: ${ACTUAL_COMMAND}"
    exit 1
fi

if [[ "${ACTUAL_BINDING}" == "${EXPECTED_BINDING}" ]]; then
    echo "   ✓ keybinding uses ${EXPECTED_BINDING}"
else
    echo "   ✗ keybinding binding mismatch: ${ACTUAL_BINDING}"
    exit 1
fi

echo
echo "3. Dry-running the service launcher..."
BEFORE=$(journalctl --user -u "${SERVICE}" -n 1 --no-pager --output=short-unix 2>/dev/null | tail -n 1 || true)
systemctl --user start "${SERVICE}"
sleep 1
if systemctl --user is-active "${SERVICE}" >/dev/null 2>&1; then
    echo "   ✓ service launch started dictation-client"
else
    echo "   ✗ service did not enter active state"
    exit 1
fi
systemctl --user stop "${SERVICE}" >/dev/null 2>&1 || true
AFTER=$(journalctl --user -u "${SERVICE}" -n 1 --no-pager --output=short-unix 2>/dev/null | tail -n 1 || true)
if [[ -n "${AFTER}" && "${AFTER}" != "${BEFORE}" ]]; then
    echo "   ✓ service produced a fresh journal entry"
else
    echo "   ✗ service journal did not change"
    exit 1
fi

echo
echo "Hotkey launcher path looks healthy."
