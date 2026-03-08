RPM_URL="$(
  curl -s https://api.github.com/repos/peteonrails/voxtype/releases/latest \
  | jq -r '.assets[] | select(.name | endswith(".rpm")) | .browser_download_url'
)"

curl -LO "$RPM_URL"
sudo dnf install ./$(basename "$RPM_URL")
voxtype setup --download
