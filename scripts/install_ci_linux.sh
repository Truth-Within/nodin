#!/usr/bin/env bash
# Only for disposable Ubuntu GitHub-hosted runners, not a user installer.
set -euo pipefail
if [[ "${GITHUB_ACTIONS:-}" != "true" || "${RUNNER_OS:-}" != "Linux" ]]; then
  echo "This script is restricted to Linux GitHub Actions runners." >&2
  exit 1
fi
# The Azure HTTP mirror stalled two jobs for 45 minutes. Keep the distribution,
# components and Signed-By settings; change only that mirror to Ubuntu HTTPS.
for source in /etc/apt/sources.list /etc/apt/sources.list.d/ubuntu.sources; do
  if [[ -f "$source" ]]; then
    sudo sed -i 's|http://azure.archive.ubuntu.com/ubuntu|https://archive.ubuntu.com/ubuntu|g; s|https://azure.archive.ubuntu.com/ubuntu|https://archive.ubuntu.com/ubuntu|g' "$source"
  fi
done
options=(-o Acquire::Retries=2 -o Acquire::http::Timeout=30 -o Acquire::https::Timeout=30)
sudo apt-get "${options[@]}" update
sudo env DEBIAN_FRONTEND=noninteractive apt-get "${options[@]}" install -y libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf xvfb dbus-x11 gnome-keyring
