#!/usr/bin/env bash
# Install pop-snip: binary + desktop entry + COSMIC floating-window rule.
#
#   ./install.sh              build from source (incremental) and install
#   ./install.sh --prebuilt   install ./pop-snip sitting next to this script
#
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BIN_DST="$HOME/.local/bin/pop-snip"
DESKTOP_DST="$HOME/.local/share/applications/pop-snip.desktop"

USE_PREBUILT=0
for arg in "$@"; do
    case "$arg" in
        --prebuilt) USE_PREBUILT=1 ;;
        -h | --help)
            sed -n '2,6p' "$0"
            exit 0
            ;;
        *)
            echo "unknown option: $arg (try --help)" >&2
            exit 2
            ;;
    esac
done

mkdir -p "$HOME/.local/bin" "$HOME/.local/share/applications"

if [ "$USE_PREBUILT" = 1 ] || [ ! -f "$SCRIPT_DIR/Cargo.toml" ]; then
    # No source tree (or explicitly asked): use a binary placed next to install.sh.
    if [ -x "$SCRIPT_DIR/pop-snip" ]; then
        cp "$SCRIPT_DIR/pop-snip" "$BIN_DST.tmp"
    elif [ -x "$SCRIPT_DIR/target/release/pop-snip" ]; then
        cp "$SCRIPT_DIR/target/release/pop-snip" "$BIN_DST.tmp"
    else
        echo "error: no prebuilt pop-snip binary found next to install.sh." >&2
        echo "       Download one from https://github.com/nicklisac/pop-snip/releases" >&2
        exit 1
    fi
else
    if ! command -v cargo >/dev/null 2>&1; then
        echo "error: Rust toolchain not found (cargo is required to build from source)." >&2
        echo "       Install Rust via https://rustup.rs, or use the prebuilt binary:" >&2
        echo "       https://github.com/nicklisac/pop-snip/releases" >&2
        exit 1
    fi
    if command -v pkg-config >/dev/null 2>&1 && ! pkg-config --exists wayland-client; then
        echo "error: wayland-client headers not found. Install them with:" >&2
        echo "       sudo apt install libwayland-dev pkg-config" >&2
        exit 1
    fi
    echo "Building pop-snip in release mode..."
    (cd "$SCRIPT_DIR" && cargo build --release)
    cp "$SCRIPT_DIR/target/release/pop-snip" "$BIN_DST.tmp"
fi
mv -f "$BIN_DST.tmp" "$BIN_DST"
chmod +x "$BIN_DST"

cat > "$DESKTOP_DST" <<EOF
[Desktop Entry]
Type=Application
Name=Pop Snip
Comment=Fast, minimal Windows-style Snipping Tool for Pop!_OS (COSMIC)
Exec="$BIN_DST"
Icon=applets-screenshooter
Terminal=false
StartupWMClass=pop-snip
Categories=Utility;Graphics;
Keywords=screenshot;snip;capture;annotate;
Actions=new-snip;

[Desktop Action new-snip]
Name=New Snip
Exec="$BIN_DST" --new
EOF

echo "Installed $BIN_DST and $DESKTOP_DST"

# Add COSMIC floating window exception so pop-snip always opens floating even with Auto-Tile on.
RULES_DIR="$HOME/.config/cosmic/com.system76.CosmicSettings.WindowRules/v1"
RULES_FILE="$RULES_DIR/tiling_exception_custom"
mkdir -p "$RULES_DIR"
if [ ! -s "$RULES_FILE" ]; then
    cat > "$RULES_FILE" <<'EOF'
[
    (
        enabled: true,
        appid: "pop-snip",
        title: ".*",
    ),
]
EOF
    echo "Added COSMIC floating window exception in $RULES_FILE"
elif ! grep -q '"pop-snip"' "$RULES_FILE"; then
    # Insert the exception before the closing bracket of the top-level RON array.
    # A naive `sed s/]/…/` would corrupt regexes containing ']' and duplicate entries,
    # so target the LAST bare ']' line, keep a backup, and require it to parse.
    closing_line="$(grep -n '^[[:space:]]*][[:space:]]*$' "$RULES_FILE" | tail -1 | cut -d: -f1 || true)"
    if [ -z "$closing_line" ]; then
        # Unusual formatting (e.g. one-line RON) — refuse to guess rather than corrupt it.
        echo "warning: unexpected format in $RULES_FILE — add this entry manually:" >&2
        echo '    ( enabled: true, appid: "pop-snip", title: ".*", ),' >&2
    else
        cp "$RULES_FILE" "$RULES_FILE.bak"
        tmp="$(mktemp)"
        {
            sed -n "1,$((closing_line - 1))p" "$RULES_FILE"
            cat <<'EOF'
    (
        enabled: true,
        appid: "pop-snip",
        title: ".*",
    ),
EOF
            sed -n "${closing_line},\$p" "$RULES_FILE"
        } > "$tmp"
        cat "$tmp" > "$RULES_FILE"
        rm -f "$tmp"
        echo "Added pop-snip to existing $RULES_FILE (backup: $RULES_FILE.bak)"
    fi
fi

case ":$PATH:" in
    *":$HOME/.local/bin:"*) ;;
    *)
        echo
        echo "note: ~/.local/bin is not in your PATH. Add it with:"
        echo '      echo '"'"'export PATH="$HOME/.local/bin:$PATH"'"'"' >> ~/.bashrc && exec bash'
        ;;
esac

echo "Tip: to paste screenshots into terminal apps, run: sudo apt install wl-clipboard"
