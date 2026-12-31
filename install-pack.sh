#!/bin/sh
# Download additional TinyASR model packs into the running bridge and restart it.
set -eu

TINYASR_COMMIT="${HEX_TINYASR_COMMIT:-c2e03f26442ab2e4b9e14c3919a85eede2f86d84}"
BASE="${HEX_TINYASR_HOME:-$HOME/.local/share/hex-tinyasr}"
MODELS="$BASE/models"
PORT="${HEX_TINYASR_PORT:-8765}"
MODELS_URL="https://raw.githubusercontent.com/dkaraush/tinyasr/$TINYASR_COMMIT/models"
mkdir -p "$MODELS"

usage() {
  cat <<'EOF'
Download one or more TinyASR model packs into the bridge and restart it.

Usage:
  install-pack.sh PACK [PACK...]   install packs (e.g. hi-mr-ur fr-de ja zh)
  install-pack.sh --list           list packs available upstream
  install-pack.sh                  show this help

The bridge automatically loads every *.tzf file in:
  ~/.local/share/hex-tinyasr/models
Languages are auto-detected for dictation when the service runs with --lang auto.
EOF
}

list_packs() {
  curl -fsSL --retry 3 "https://api.github.com/repos/dkaraush/tinyasr/contents/models?ref=$TINYASR_COMMIT" |
    python3 -c 'import json,sys
items=json.load(sys.stdin)
for x in items:
    n=x["name"]
    if n.endswith(".tzf.gz"):
        print("%-28s %5.1f MB" % (n[:-7], x["size"]/1048576))'
}

verify_sha256() {
  file=$1
  name=$2
  [ -f "$BASE/models.sha256" ] || return 0
  expected=$(awk -v f="$name" '$2 == f { print $1 }' "$BASE/models.sha256")
  if [ -n "$expected" ]; then
    actual=$(sha256sum "$file" | awk '{ print $1 }')
    if [ "$actual" != "$expected" ]; then
      rm -f "$file"
      echo "checksum mismatch for $name (expected $expected, got $actual)" >&2
      exit 1
    fi
  fi
}

case "${1:-}" in
  ""|-h|--help)
    usage
    exit 0
    ;;
  --list)
    list_packs
    exit 0
    ;;
esac

for raw in "$@"; do
  pack="$raw"
  pack="${pack%.tzf.gz}"
  pack="${pack%.tzf}"
  case "$pack" in
    ""|*[!a-z0-9-]*)
      echo "invalid pack name: $raw (use lowercase letters, digits, hyphens)" >&2
      exit 2
      ;;
  esac
  gz="$MODELS/$pack.tzf.gz"
  tzf="$MODELS/$pack.tzf"
  if [ -s "$tzf" ]; then
    echo "$pack: already installed"
    continue
  fi
  url="$MODELS_URL/$pack.tzf.gz"
  echo "$pack: downloading"
  curl -fsSL --retry 3 -o "$gz.part" "$url"
  mv -f "$gz.part" "$gz"
  verify_sha256 "$gz" "$pack.tzf.gz"
  if ! gunzip -c "$gz" > "$tzf.part"; then
    rm -f "$tzf.part"
    echo "failed to decompress $pack.tzf.gz" >&2
    exit 1
  fi
  mv -f "$tzf.part" "$tzf"
  echo "$pack: installed"
done

systemctl --user restart hex-tinyasr
sleep 2
if ! systemctl --user is-active --quiet hex-tinyasr; then
  echo "bridge failed to start; recent log:" >&2
  journalctl --user -u hex-tinyasr -n 30 --no-pager -o cat >&2 || true
  exit 1
fi
printf 'bridge is running: '
curl -fsS "http://127.0.0.1:$PORT/health"
echo
