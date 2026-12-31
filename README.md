# hex-tinyasr

Use the [TinyASR](https://github.com/dkaraush/tinyasr) speech recognition engine inside [Hex](https://anoma.ly/hex) dictation on Linux.

Hex only imports GGUF models, while TinyASR ships its own INT4 `.tzf` runtime. `hex-tinyasr` bridges the two: it runs a small local OpenAI-compatible transcription server in front of TinyASR and connects Hex's **Labs › Remote dictation › Custom API** to it. Everything stays on `127.0.0.1` — no audio leaves your machine.

## One-line install

Run this in a **graphical desktop terminal** on a Linux machine:

```sh
curl -fsSL https://raw.githubusercontent.com/code-sharad/hex-tinyasr/main/install.sh | sh
```

No `sudo` is needed. The installer sets up TinyASR, the bridge service, and Hex dictation routing.

> Prefer to inspect the script first?
> ```sh
> curl -fsSL https://raw.githubusercontent.com/code-sharad/hex-tinyasr/main/install.sh -o install.sh
> less install.sh
> sh install.sh
> ```

## Features

- **TinyASR inside Hex dictation** through a local OpenAI-compatible `POST /v1/audio/transcriptions` endpoint.
- **Multilingual with automatic language detection** — `tinylid` detects the spoken language among loaded packs and routes to the matching TinyASR model.
- **Works with Hex's Remote Dictation Custom API** (`openai-transcriptions`), loopback only, no API key.
- **Simple language packs** — default install includes English, Spanish, Italian, Portuguese, Hindi, Marathi, and Urdu; add more with one command.
- **Reproducible build** — vendored TinyASR source pinned to a commit, model downloads pinned and SHA-256 checked, bridge has zero third-party Rust dependencies.
- **Idempotent installer** — safe to re-run to update the bridge, service unit, or Hex settings.
- **Clean uninstall** — returns Hex to its local speech model and removes the bridge.

## How it works

```text
Hex dictation (WAV + hotwords)
        │  POST http://127.0.0.1:8765/v1/audio/transcriptions
        ▼
hex-tinyasr-bridge
        │  tinylid detects spoken language
        ▼
TinyASR model packs (*.tzf)
  ├── en-es-it-pt  (English, Spanish, Italian, Portuguese)
  ├── hi-mr-ur     (Hindi, Marathi, Urdu)
  └── any extra packs installed in ~/.local/share/hex-tinyasr/models/
        │
        ▼
{"text": "..."} → Hex pastes the transcript
```

Hex sends dictation audio to the bridge only when:

- `labs.remote_dictation` is enabled,
- `remote_transcription.backend` is `custom`,
- `remote_transcription.use_for.dictation` is enabled.

The installer configures all of those automatically.

## Requirements

- Linux desktop with a **systemd user session**
- `curl`, `tar`, `gunzip`, `sha256sum`
- Network access during install (GitHub, Hex release service, and rustup if needed)
- Rust 1.85+ — installed automatically with a minimal rustup toolchain if `cargo` is missing
- Hex — if missing or on a build without Remote Dictation, the installer installs the official Hex Dev build

Not supported on macOS or Windows (the bridge service is a Linux systemd user unit).

## What the installer does

1. Downloads the `hex-tinyasr` source archive from this repository (or uses the local checkout when run from one).
2. Installs the bridge source and vendored TinyASR crate under `~/.local/share/hex-tinyasr/`.
3. Builds the release binary with Rust (installing rustup if needed).
4. Downloads TinyASR model packs and verifies checksums against `models.sha256`.
5. Installs and starts `~/.config/systemd/user/hex-tinyasr.service` on `127.0.0.1:8765`.
6. Installs/updates Hex to the official Dev channel only if it lacks Remote Dictation.
7. Enables `remote-dictation` and configures Hex's Custom API settings to use `http://127.0.0.1:8765/v1` with model `tinyasr`.
8. Verifies the bridge health endpoint and Hex configuration.

## Options

Environment variables work with the one-line install:

```sh
# Choose initial model packs
curl -fsSL https://raw.githubusercontent.com/code-sharad/hex-tinyasr/main/install.sh \
  | HEX_TINYASR_PACKS="en-es-it-pt hi-mr-ur fr-de" sh

# Bridge only, don't touch Hex
curl -fsSL https://raw.githubusercontent.com/code-sharad/hex-tinyasr/main/install.sh \
  | HEX_TINYASR_SKIP_HEX=1 sh
```

When run from a checkout, flags are also available:

```sh
./install.sh --packs "en-es-it-pt hi-mr-ur fr-de"
./install.sh --port 8765
./install.sh --skip-hex
./install.sh --uninstall
./install.sh --help
```

| Variable / option | Default | Description |
|---|---|---|
| `--packs` / `HEX_TINYASR_PACKS` | `en-es-it-pt hi-mr-ur` | Space-separated TinyASR pack names to download initially |
| `--port` / `HEX_TINYASR_PORT` | `8765` | Loopback port for the bridge |
| `--skip-hex` / `HEX_TINYASR_SKIP_HEX=1` | `0` | Install/update the bridge only; leave Hex alone |
| `HEX_TINYASR_NO_RUSTUP=1` | `0` | Fail instead of auto-installing Rust when missing |
| `HEX_TINYASR_REPO` | `code-sharad/hex-tinyasr` | GitHub `owner/repo` used by the curl installer to fetch the source archive |
| `HEX_TINYASR_REF` | `main` | Git ref used for the source archive |
| `--uninstall` | — | Remove the service and bridge; `hex labs off remote-dictation` |

## Language packs

Default install: `en-es-it-pt` and `hi-mr-ur`.

Add more languages at any time:

```sh
~/.local/share/hex-tinyasr/install-pack.sh --list
~/.local/share/hex-tinyasr/install-pack.sh fr-de
~/.local/share/hex-tinyasr/install-pack.sh ja zh
~/.local/share/hex-tinyasr/install-pack.sh gu-bn-pa-si-or-as
```

Each pack is ~30–38 MB compressed and loaded at bridge startup. Expect roughly 40–80 MB of RAM per loaded pack and a slightly slower startup when adding many packs.

Common packs:

| Pack | Languages |
|---|---|
| `en-es-it-pt` | English, Spanish, Italian, Portuguese |
| `hi-mr-ur` | Hindi, Marathi, Urdu |
| `gu-bn-pa-si-or-as` | Gujarati, Bengali, Punjabi, Sinhala, Odia, Assamese |
| `ta-te-kn-ml` | Tamil, Telugu, Kannada, Malayalam |
| `en-ru-uk` | English, Russian, Ukrainian |
| `fr-de` | French, German |
| `pl-cs-sk` | Polish, Czech, Slovak |
| `nl-sv-no-da-is-af` | Dutch, Swedish, Norwegian, Danish, Icelandic, Afrikaans |
| `bg-sr-hr-bs-sl-mk` | Bulgarian, Serbian, Croatian, Bosnian, Slovenian, Macedonian |
| `hu-fi-et` | Hungarian, Finnish, Estonian |
| `ro-sq` | Romanian, Albanian |
| `lt-lv` | Lithuanian, Latvian |
| `kk-ky` | Kazakh, Kyrgyz |
| `tr-az` | Turkish, Azerbaijani |
| `ka-hy` | Georgian, Armenian |
| `id-ms` | Indonesian, Malay |
| `th-lo` | Thai, Lao |
| `zh`, `yue` | Chinese (Simplified/Traditional), Cantonese |
| `ja`, `ko`, `vi` | Japanese, Korean, Vietnamese |
| `ar`, `fa`, `he` | Arabic, Persian, Hebrew |
| `en-fa`, `en-km` | English+Persian, English+Khmer |
| `el`, `bn`, `am`, `my`, `mn`, `be`, `tg`, `tk`, `uz`, `ku`, `tt-ba` | Greek, Bengali, Amharic, Burmese, Mongolian, Belarusian, Tajik, Turkmen, Uzbek, Kurdish, Tatar/Bashkir |

Run `install-pack.sh --list` for the exact upstream list.

**Note:** TinyASR recognizes one language per dictation. Switching languages between dictations is automatic; mixed-language speech in a single dictation may be less accurate.

## What gets installed

| Path | Purpose |
|---|---|
| `~/.local/share/hex-tinyasr/bridge/` | Bridge source + `target/release/hex-tinyasr-bridge` |
| `~/.local/share/hex-tinyasr/tinyasr/` | Vendored TinyASR crate (Apache-2.0) |
| `~/.local/share/hex-tinyasr/models/` | Model packs (`.tzf`), `silero_vad.onnx`, `tinylid.bin` |
| `~/.local/share/hex-tinyasr/install-pack.sh` | Add extra language packs |
| `~/.config/systemd/user/hex-tinyasr.service` | systemd user service |
| `~/.local/share/hex-tinyasr/README.md` | Installed copy of this documentation |

Hex settings written by the installer:

```text
labs.remote_dictation=true
remote_transcription.backend=custom
remote_transcription.custom.protocol=openai-transcriptions
remote_transcription.custom.base_url=http://127.0.0.1:8765/v1
remote_transcription.custom.provider_id=custom
remote_transcription.custom.model_id=tinyasr
remote_transcription.custom.image_input=false
remote_transcription.use_for.dictation=true
```

## Verify

```sh
curl http://127.0.0.1:8765/health
systemctl --user is-active hex-tinyasr
systemctl --user status hex-tinyasr --no-pager
```

Expected health output:

```json
{"ok":true,"model":"tinyasr","models":["en-es-it-pt","hi-mr-ur"],"languages":"en,es,it,pt,hi,hi-Deva,mr,mr-Deva,ur","language":"auto"}
```

Check that Hex is routing dictation remotely:

```sh
export PATH="$HOME/.local/bin:$PATH"
hex settings get labs.remote_dictation
hex settings get remote_transcription.backend
hex settings get remote_transcription.custom.base_url
hex logs --process -n 30
```

During dictation, the process log should show:

```text
remote transcription request prepared backend="custom" protocol="openai-transcriptions" ...
transcribed Linux dictation source="remote" ...
```

The bridge journal shows the detected language, chosen pack, and inference time:

```sh
journalctl --user -u hex-tinyasr -n 20 --no-pager -o cat
# transcribed 4.34s with model hi-mr-ur (language hi) in 81ms
```

## Troubleshooting

**Bridge not running**

```sh
systemctl --user status hex-tinyasr
journalctl --user -u hex-tinyasr -n 50 --no-pager -o cat
systemctl --user restart hex-tinyasr
```

**Hex is still using the local model**

```sh
export PATH="$HOME/.local/bin:$PATH"
hex labs list | grep remote-dictation
hex labs on remote-dictation
hex settings get remote_transcription.use_for.dictation
```

**A language is detected but its pack is not downloaded**

Install it and the bridge will restart automatically:

```sh
~/.local/share/hex-tinyasr/install-pack.sh <pack>
```

**Installer says systemd user session is not available**

Run the installer from your graphical desktop terminal, not a bare SSH session. If you must use SSH, set up `XDG_RUNTIME_DIR` and `DBUS_SESSION_BUS_ADDRESS` for your logged-in user session first.

**Rust version too old**

TinyASR requires Rust 1.85+ (edition 2024):

```sh
rustup update stable
```

**Check model/checksum downloads**

```sh
cd ~/.local/share/hex-tinyasr/models
sha256sum -c ../models.sha256
```

## Scope and limitations

- Remote dictation covers **Dictation** and, if you enable `remote_transcription.use_for.annotate`, **Annotate**.
- **Meetings**, **live streams**, and **`hex transcribe`** continue to use Hex's local speech model.
- Hex Dev is required for the Remote Dictation lab. The installer installs the official Dev build from Hex's release service if needed; Hex updates itself on the Dev channel.
- The bridge serves one request at a time; Hex sends dictation clips sequentially.
- The bridge has no authentication because it binds only to `127.0.0.1`. Do not expose it on a public interface.

## Development

```sh
git clone https://github.com/code-sharad/hex-tinyasr.git
cd hex-tinyasr
# edit bridge/src/main.rs
./install.sh --skip-hex      # rebuilds and restarts the bridge only
```

Bridge structure:

- `bridge/src/main.rs` — HTTP server, multipart/WAV parsing, model routing, tinylid detection.
- `bridge/Cargo.toml` — depends only on the local `tinyasr` path crate.
- `tinyasr/` — vendored upstream TinyASR crate at commit `c2e03f26442ab2e4b9e14c3919a85eede2f86d84` (Apache-2.0, see `tinyasr/LICENSE`).
- `install-pack.sh` — downloads extra model packs from the pinned TinyASR commit.

## Uninstall

```sh
curl -fsSL https://raw.githubusercontent.com/code-sharad/hex-tinyasr/main/install.sh | sh -s -- --uninstall
```

Or from a checkout: `./install.sh --uninstall`.

This turns off the Remote Dictation lab (Hex returns to local dictation), stops and removes `hex-tinyasr.service`, and deletes `~/.local/share/hex-tinyasr`. Hex itself is left installed.

To move Hex back to the Stable channel:

```sh
curl -fsSL https://anoma.ly/hex/files/install-linux.sh | HEX_INSTALL_CHANNEL=stable sh
```

## Credits

- [TinyASR](https://github.com/dkaraush/tinyasr) by dkaraush — speech recognition library and models (Apache-2.0).
- [Hex](https://anoma.ly/hex) — local dictation app with Remote Dictation / Custom API support.

## License

The bridge, installer, and documentation in this repository are MIT-licensed (see `LICENSE`). The vendored TinyASR crate in `tinyasr/` remains under the Apache License 2.0 (see `tinyasr/LICENSE`).
