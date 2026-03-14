#!/bin/bash
set -euo pipefail

tmp_dir="$(mktemp -d)"
cleanup() {
  rm -rf "$tmp_dir"
}
trap cleanup EXIT

RPM_URL="$(
  curl -s https://api.github.com/repos/peteonrails/voxtype/releases/latest \
  | jq -r '.assets[] | select(.name | endswith(".rpm")) | .browser_download_url'
)"

rpm_path="$tmp_dir/$(basename "$RPM_URL")"
curl -L "$RPM_URL" -o "$rpm_path"
sudo dnf install "$rpm_path"
voxtype setup --download
