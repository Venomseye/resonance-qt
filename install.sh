#!/bin/sh
# Build and install Resonance (Qt 6) for the current user.
#   ./install.sh               install to ~/.local
#   ./install.sh --uninstall   remove it (settings and library cache are kept)
#   PREFIX=/some/dir ./install.sh
set -eu
cd "$(dirname "$0")"
PREFIX="${PREFIX:-$HOME/.local}"
BIN="$PREFIX/bin/resonance-qt"
APPS="$PREFIX/share/applications"
DESKTOP="$APPS/dev.resonance.Player.Qt.desktop"
ICON="$PREFIX/share/icons/hicolor/scalable/apps/dev.resonance.Player.svg"

case "${1:-}" in
    --uninstall)
        rm -f "$BIN" "$DESKTOP"
        # The GTK version uses the same icon; leave it if that app is installed.
        [ -e "$APPS/dev.resonance.Player.desktop" ] || rm -f "$ICON"
        echo "Removed Resonance (Qt)."
        exit 0 ;;
    "") ;;
    *) echo "Unknown option: $1" >&2; exit 2 ;;
esac

if ! command -v cargo >/dev/null || ! command -v pkg-config >/dev/null ||
    ! pkg-config --exists Qt6Widgets gstreamer-1.0 gstreamer-audio-1.0; then
    cat >&2 <<'MSG'
Missing build requirements. Install them first:

  Arch:
    sudo pacman -S --needed base-devel rust qt6-base qt6-svg gstreamer \
      gst-plugins-base gst-plugins-good gst-plugins-bad gst-plugins-ugly gst-libav \
      noto-fonts noto-fonts-cjk

  Debian/Ubuntu (also needs a recent Rust from https://rustup.rs):
    sudo apt install build-essential pkg-config qt6-base-dev libgl-dev libqt6svg6 \
      libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
      gstreamer1.0-plugins-good gstreamer1.0-plugins-bad gstreamer1.0-libav \
      fonts-noto-core fonts-noto-cjk
MSG
    exit 1
fi

cargo build --release --locked -p resonance-qt
install -Dm755 "${CARGO_TARGET_DIR:-target}/release/resonance-qt" "$BIN"
install -Dm644 data/icons/hicolor/scalable/apps/dev.resonance.Player.svg "$ICON"
install -Dm644 data/dev.resonance.Player.Qt.desktop "$DESKTOP"
# Full path, so the menu entry works even if ~/.local/bin is not in PATH.
sed -i "s|^Exec=.*|Exec=\"$BIN\" %U|" "$DESKTOP"
command -v update-desktop-database >/dev/null && update-desktop-database "$APPS" 2>/dev/null || true
echo "Installed $BIN"
if command -v fc-list >/dev/null && { [ -z "$(fc-list :lang=ja)" ] || [ -z "$(fc-list :lang=ko)" ]; }; then
    echo "No Japanese/Korean font found, so that text will show as boxes. Install one:"
    echo "  Arch: sudo pacman -S noto-fonts-cjk    Debian/Ubuntu: sudo apt install fonts-noto-cjk"
fi
