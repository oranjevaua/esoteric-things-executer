#!/usr/bin/env bash
# Register Wieen in the desktop application menu.
# Writes ~/.local/share/applications/wieen-ui.desktop pointing at this repo.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"   # repo root
bin="$here/rust/target/release/wieen-ui"
icon="$here/docs/wieen-ui.svg"
apps="$HOME/.local/share/applications"
desk="$apps/wieen-ui.desktop"

if [ ! -x "$bin" ]; then
    echo "building wieen-ui ..."
    ( cd "$here/rust" && CARGO_TARGET_DIR="$here/rust/target" cargo build --release -p wieen-ui )
fi

mkdir -p "$apps"
cat > "$desk" <<EOF
[Desktop Entry]
Type=Application
Name=Wieen
GenericName=Roblox Injector
Comment=Inject Luau into Roblox (via Sober)
Exec=env WIEEN_REPO=$here $bin
Icon=$icon
Terminal=false
Categories=Game;Utility;Development;
Keywords=roblox;luau;executor;injector;wieen;
StartupNotify=true
EOF

echo "installed: $desk"
command -v update-desktop-database >/dev/null 2>&1 \
    && update-desktop-database "$apps" 2>/dev/null || true
echo "Wieen should now appear in the application menu."
