#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROFILE_ENTRY="tplayer"

info() { printf '==> %s\n' "$*"; }
warn() { printf 'warning: %s\n' "$*" >&2; }
fail() { printf 'error: %s\n' "$*" >&2; exit 1; }

if [[ ! -f "$SCRIPT_DIR/flake.nix" ]]; then
    fail "install.sh должен лежать в корне репозитория Tplayer"
fi

# With Nix, install the flake directly. Re-running upgrades the existing
# profile entry instead of adding a duplicate.
if command -v nix >/dev/null 2>&1; then
    if nix profile list 2>/dev/null | grep -q 'Name:.*tplayer'; then
        info "Tplayer уже установлен, обновляю профиль…"
        nix profile upgrade "$PROFILE_ENTRY" --refresh
    else
        info "Устанавливаю Tplayer через Nix…"
        nix profile add "path:$SCRIPT_DIR#tplayer"
    fi
    command -v tp >/dev/null 2>&1 || fail "tp не появился в PATH"
    info "Готово. Запустите: tp"
    info "Первый вход в SoundCloud: tp login"
    exit 0
fi

# Fallback for systems without Nix.
command -v cargo >/dev/null 2>&1 || fail "Нужен Nix или Rust toolchain (cargo)"

info "Собираю Tplayer через cargo…"
cargo build --release --manifest-path "$SCRIPT_DIR/Cargo.toml"

BIN_DIR="${HOME}/.local/bin"
mkdir -p "$BIN_DIR"
install -m 755 "$SCRIPT_DIR/target/release/tplayer" "$BIN_DIR/tplayer"
ln -sfn tplayer "$BIN_DIR/tp"

for dependency in mpv yt-dlp cava chafa xdg-open; do
    command -v "$dependency" >/dev/null 2>&1 || warn "$dependency не найден в PATH"
done

case ":$PATH:" in
    *":$BIN_DIR:"*) ;;
    *) warn "Добавьте $BIN_DIR в PATH" ;;
esac

info "Готово. Запустите: tp"
info "Первый вход в SoundCloud: tp login"
