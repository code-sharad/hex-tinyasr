#!/bin/sh
# Install the TinyASR bridge and point Hex's Remote Dictation Custom API at it.
# Linux desktop (systemd user session) only.
set -eu

VERSION="0.1.0"
GITHUB_REPO="${HEX_TINYASR_REPO:-code-sharad/hex-tinyasr}"
GITHUB_REF="${HEX_TINYASR_REF:-main}"
TINYASR_COMMIT="c2e03f26442ab2e4b9e14c3919a85eede2f86d84"
DEFAULT_PACKS="en-es-it-pt hi-mr-ur"
TINYASR_MODELS_URL="https://raw.githubusercontent.com/dkaraush/tinyasr/$TINYASR_COMMIT/models"
HEX_INSTALLER_URL="https://anoma.ly/hex/files/install-linux.sh"

script_dir=$(CDPATH= cd -- "$(dirname -- "$0")" 2>/dev/null && pwd || pwd)
base="$HOME/.local/share/hex-tinyasr"
models_dir="$base/models"
systemd_dir="$HOME/.config/systemd/user"
unit="$systemd_dir/hex-tinyasr.service"
hex_bin="$HOME/.local/bin/hex"

PORT="${HEX_TINYASR_PORT:-8765}"
PACKS="${HEX_TINYASR_PACKS:-$DEFAULT_PACKS}"
SKIP_HEX="${HEX_TINYASR_SKIP_HEX:-0}"
UNINSTALL=0
TMP_DIR=""

cleanup() {
  if [ -n "${TMP_DIR:-}" ] && [ -d "$TMP_DIR" ]; then
    rm -rf "$TMP_DIR"
  fi
}
trap cleanup EXIT INT TERM

fail() {
  echo "error: $*" >&2
  exit 1
}

usage() {
  cat <<EOF
hex-tinyasr installer $VERSION

Installs a local TinyASR sidecar and connects Hex dictation to it through
Labs > Remote dictation > Custom API. Linux with a systemd user session.

Usage:
  ./install.sh [options]

Options:
  --packs "PACK..."   TinyASR packs to download (default: $DEFAULT_PACKS)
  --port PORT         Loopback port for the bridge (default: 8765)
  --skip-hex          Install/update the bridge only; do not touch Hex
  --uninstall         Remove the bridge service and files; return Hex to local
  -h, --help          Show this help

Environment:
  HEX_TINYASR_PACKS      Same as --packs
  HEX_TINYASR_PORT       Same as --port
  HEX_TINYASR_SKIP_HEX=1 Same as --skip-hex
  HEX_TINYASR_NO_RUSTUP=1 Fail instead of auto-installing Rust when missing

What it does:
  1. Vendors the pinned TinyASR crate/source under ~/.local/share/hex-tinyasr
  2. Builds the Rust bridge (installs minimal Rust via rustup if missing)
  3. Downloads the model packs and checks their SHA-256
  4. Installs and starts the systemd user service hex-tinyasr.service
  5. Installs the official Hex Dev build if Hex lacks Remote Dictation, then
     enables the lab and configures remote_transcription.* for the bridge
EOF
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --packs)
      [ "$#" -ge 2 ] || fail "--packs needs a value"
      PACKS="$2"
      shift 2
      ;;
    --port)
      [ "$#" -ge 2 ] || fail "--port needs a value"
      PORT="$2"
      shift 2
      ;;
    --skip-hex)
      SKIP_HEX=1
      shift
      ;;
    --uninstall)
      UNINSTALL=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      fail "unknown option: $1 (try --help)"
      ;;
  esac
done

case "$PORT" in
  ''|*[!0-9]*) fail "port must be a number: $PORT" ;;
esac
if [ "$PORT" -lt 1 ] || [ "$PORT" -gt 65535 ]; then
  fail "port out of range: $PORT"
fi

export PATH="$HOME/.local/bin:$HOME/.cargo/bin:$PATH"

if [ "$UNINSTALL" = 1 ]; then
  if [ -x "$hex_bin" ] && "$hex_bin" labs list 2>/dev/null | grep -q '^remote-dictation'; then
    "$hex_bin" labs off remote-dictation >/dev/null 2>&1 || true
  fi
  if command -v systemctl >/dev/null 2>&1; then
    systemctl --user disable --now hex-tinyasr.service >/dev/null 2>&1 || true
  fi
  rm -f "$unit"
  if command -v systemctl >/dev/null 2>&1; then
    systemctl --user daemon-reload >/dev/null 2>&1 || true
  fi
  rm -rf "$base"
  echo "Removed hex-tinyasr. Hex dictation is back on its local model."
  exit 0
fi

# Validate the requested pack names up front.
valid_packs=""
for raw in $PACKS; do
  pack="${raw%.tzf.gz}"
  pack="${pack%.tzf}"
  case "$pack" in
    ''|*[!a-z0-9-]*) fail "invalid pack name: $raw (use lowercase letters, digits, hyphens)" ;;
  esac
  case " $valid_packs " in
    *" $pack "*) ;;
    *) valid_packs="${valid_packs:+$valid_packs }$pack" ;;
  esac
done
[ -n "$valid_packs" ] || fail "no TinyASR packs requested"
PACKS="$valid_packs"

for tool in curl sha256sum gunzip systemctl; do
  command -v "$tool" >/dev/null 2>&1 || fail "required command not found: $tool"
done
systemctl --user show-environment >/dev/null 2>&1 \
  || fail "systemd user session is not available; run this from your desktop session"

TMP_DIR=$(mktemp -d "${TMPDIR:-/tmp}/hex-tinyasr-install.XXXXXX")

# Piped installs (`curl ... | sh`) have no package files beside $0; fetch the
# repository archive for the requested ref.
if [ ! -f "$script_dir/bridge/Cargo.toml" ] \
  || [ ! -f "$script_dir/tinyasr/Cargo.toml" ] \
  || [ ! -f "$script_dir/models.sha256" ]; then
  command -v tar >/dev/null 2>&1 || fail "required command not found: tar"
  [ -n "$GITHUB_REPO" ] || fail "could not locate package files beside the script; set HEX_TINYASR_REPO or use a checkout"
  echo "==> Downloading hex-tinyasr source ($GITHUB_REPO@$GITHUB_REF)"
  mkdir -p "$TMP_DIR/src"
  curl -fsSL --proto '=https' --retry 3 \
    -o "$TMP_DIR/hex-tinyasr.tar.gz" \
    "https://github.com/$GITHUB_REPO/archive/refs/heads/$GITHUB_REF.tar.gz"
  tar -xzf "$TMP_DIR/hex-tinyasr.tar.gz" -C "$TMP_DIR/src"
  src_root=$(find "$TMP_DIR/src" -maxdepth 3 -type f -path '*/bridge/Cargo.toml' -print -quit | sed 's|/bridge/Cargo.toml$||')
  [ -n "$src_root" ] || fail "downloaded archive did not contain bridge/Cargo.toml"
  script_dir="$src_root"
fi

# Rust 1.85+ is needed for TinyASR's edition 2024 crate.
if ! command -v cargo >/dev/null 2>&1 || ! command -v rustc >/dev/null 2>&1; then
  if [ "${HEX_TINYASR_NO_RUSTUP:-0}" = 1 ]; then
    fail "Rust 1.85+ not found; install it with https://rustup.rs and rerun"
  fi
  echo "==> Rust not found; installing a minimal toolchain with rustup"
  curl -fsSL --proto '=https' --tlsv1.2 -o "$TMP_DIR/rustup-init.sh" https://sh.rustup.rs
  sh "$TMP_DIR/rustup-init.sh" -y --profile minimal --no-modify-path
  export PATH="$HOME/.cargo/bin:$PATH"
fi
command -v cargo >/dev/null 2>&1 || fail "cargo still not found after installing Rust"
rust_version=$(rustc --version | awk '{print $2}')
rust_major=${rust_version%%.*}
rust_rest=${rust_version#*.}
rust_minor=${rust_rest%%.*}
if [ "$rust_major" -lt 1 ] || { [ "$rust_major" -eq 1 ] && [ "$rust_minor" -lt 85 ]; }; then
  fail "Rust 1.85+ required (found $rust_version); run 'rustup update stable' and rerun"
fi

echo "==> Installing bridge source into $base"
mkdir -p "$base/bridge" "$models_dir" "$systemd_dir"
rm -rf "$base/bridge/src" "$base/tinyasr"
mkdir -p "$base/bridge/src"
install -m 0644 "$script_dir/bridge/Cargo.toml" "$base/bridge/Cargo.toml"
install -m 0644 "$script_dir/bridge/Cargo.lock" "$base/bridge/Cargo.lock"
install -m 0644 "$script_dir/bridge/src/main.rs" "$base/bridge/src/main.rs"
cp -R "$script_dir/tinyasr" "$base/tinyasr"
install -m 0755 "$script_dir/install-pack.sh" "$base/install-pack.sh"
install -m 0644 "$script_dir/models.sha256" "$base/models.sha256"
install -m 0644 "$script_dir/README.md" "$base/README.md"

echo "==> Building hex-tinyasr-bridge (release)"
(
  cd "$base/bridge"
  cargo build --release --locked --offline
)

verify_sha256() {
  file=$1
  name=$2
  expected=$(awk -v f="$name" '$2 == f { print $1 }' "$script_dir/models.sha256")
  if [ -n "$expected" ]; then
    actual=$(sha256sum "$file" | awk '{ print $1 }')
    if [ "$actual" != "$expected" ]; then
      rm -f "$file"
      fail "checksum mismatch for $name (expected $expected, got $actual)"
    fi
  fi
}

install_model() {
  name=$1
  gz="$models_dir/$name.gz"
  raw="$models_dir/$name"
  if [ -s "$raw" ]; then
    return 0
  fi
  if [ ! -s "$gz" ]; then
    echo "==> Downloading $name.gz"
    curl -fsSL --proto '=https' --retry 3 -o "$gz.part" "$TINYASR_MODELS_URL/$name.gz"
    mv -f "$gz.part" "$gz"
  fi
  verify_sha256 "$gz" "$name.gz"
  gunzip -c "$gz" > "$raw.part"
  mv -f "$raw.part" "$raw"
  echo "    installed $name"
}

echo "==> Installing TinyASR runtime files and model packs"
install_model silero_vad.onnx
install_model tinylid.bin
for pack in $PACKS; do
  install_model "$pack.tzf"
done

echo "==> Installing systemd user service"
base_unit=$(printf '%s' "$base" | sed 's/%/%%/g')
cat > "$unit" <<EOF
[Unit]
Description=TinyASR bridge for Hex (local OpenAI-compatible transcription)
After=default.target

[Service]
Type=simple
ExecStart="$base_unit/bridge/target/release/hex-tinyasr-bridge" --model-dir "$base_unit/models" --vad "$base_unit/models/silero_vad.onnx" --tinylid "$base_unit/models/tinylid.bin" --lang auto --bind 127.0.0.1:$PORT --beam 4 --threads 4
Restart=on-failure
RestartSec=2

[Install]
WantedBy=default.target
EOF

systemctl --user daemon-reload
systemctl --user enable hex-tinyasr.service >/dev/null
systemctl --user restart hex-tinyasr.service

attempt=0
healthy=0
while [ "$attempt" -lt 30 ]; do
  if curl -fsS --max-time 1 "http://127.0.0.1:$PORT/health" >/dev/null 2>&1; then
    healthy=1
    break
  fi
  attempt=$((attempt + 1))
  sleep 0.5
done
if [ "$healthy" != 1 ]; then
  echo "error: bridge did not become healthy; recent log:" >&2
  journalctl --user -u hex-tinyasr.service -n 30 --no-pager -o cat >&2 || true
  exit 1
fi
echo "==> Bridge is healthy on http://127.0.0.1:$PORT"

if [ "$SKIP_HEX" != 1 ]; then
  echo "==> Configuring Hex"
  installed_hex=0
  if [ ! -x "$hex_bin" ] || ! "$hex_bin" labs list 2>/dev/null | grep -q '^remote-dictation'; then
    echo "==> Installing the official Hex Dev build (Remote Dictation requires it)"
    curl -fsSL --proto '=https' -o "$TMP_DIR/install-linux.sh" "$HEX_INSTALLER_URL"
    HEX_INSTALL_CHANNEL=dev sh "$TMP_DIR/install-linux.sh"
    installed_hex=1
  fi
  [ -x "$hex_bin" ] || fail "Hex was not installed at $hex_bin"

  if [ "$installed_hex" = 1 ]; then
    "$hex_bin" restart >/dev/null 2>&1 || systemctl --user restart hex.service >/dev/null 2>&1 || true
  fi
  "$hex_bin" start >/dev/null 2>&1 || fail "Hex did not start; run 'hex start' and check ~/.local/share/hex/process.log"

  "$hex_bin" labs on remote-dictation >/dev/null
  "$hex_bin" settings set remote_transcription.backend custom >/dev/null
  "$hex_bin" settings set remote_transcription.custom.protocol openai-transcriptions >/dev/null
  "$hex_bin" settings set remote_transcription.custom.base_url "http://127.0.0.1:$PORT/v1" >/dev/null
  "$hex_bin" settings set remote_transcription.custom.provider_id custom >/dev/null
  "$hex_bin" settings set remote_transcription.custom.model_id tinyasr >/dev/null
  "$hex_bin" settings set remote_transcription.custom.image_input off >/dev/null
  "$hex_bin" settings set remote_transcription.use_for.dictation on >/dev/null

  # Reload from disk so the new remote settings are definitely picked up.
  "$hex_bin" restart >/dev/null 2>&1 || systemctl --user restart hex.service >/dev/null 2>&1 || true
  "$hex_bin" start >/dev/null 2>&1 || true
  echo "==> Hex configured for TinyASR remote dictation"
fi

echo
echo "Installed hex-tinyasr $VERSION"
echo "Health: $(curl -fsS "http://127.0.0.1:$PORT/health")"
echo "Logs:   journalctl --user -u hex-tinyasr -n 50 --no-pager"
echo "Add more language packs: $base/install-pack.sh <pack> (see --list)"
if [ "$SKIP_HEX" = 0 ]; then
  echo "Hex:    dictation now routes through TinyASR; labs.remote_dictation=true"
fi
