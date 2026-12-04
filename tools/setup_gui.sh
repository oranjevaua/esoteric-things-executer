#!/usr/bin/env bash
# Prepare a private venv with PyQt6 for the Wieen interface.
# Idempotent: does nothing if the venv already imports PyQt6.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
venv="$here/work/gui-venv"

if [ -x "$venv/bin/python3" ] && "$venv/bin/python3" -c 'import PyQt6' 2>/dev/null; then
    echo "PyQt6 already available in $venv"
    exit 0
fi

echo "Creating venv at $venv ..."
python3 -m venv "$venv"
echo "Installing PyQt6 ..."
"$venv/bin/pip" install --upgrade pip >/dev/null 2>&1 || true
"$venv/bin/pip" install --only-binary=:all: PyQt6
echo "Done. Launch with: ./wieen-gui"
