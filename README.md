# QuotaBar

A macOS menu bar utility that shows remaining quota and reset countdowns for Claude Code and Gemini (Antigravity) accounts.

## How it works

- Active quota checks run strictly through the official `claude` and `agy` CLIs via `quotabar-core`.
- No OAuth tokens are read, stored, or sent by QuotaBar.
- Hover the menu bar icon to preview; click to pin; click a card's age to refresh manually.
- The Usage tab counts tokens per day and model from local logs only: Claude Code, Codex, `agy`, Gemini CLI, OpenCode and pi.
- Several Gemini accounts: Settings > Add account signs in through `agy` in a separate folder, so every account stays live and your own sign-in is not touched.
- Each Gemini account is recognized by the address `agy login --status` reports, and stays listed after you switch.

## Requirements

- macOS 14 or later
- Swift 6 / Xcode Command Line Tools
- Rust (for `core/`)

## Build and install

```bash
./build.sh
```

Installs `QuotaBar.app` into `/Applications`.

## License

MIT — see [LICENSE](LICENSE). The bundled Poppins and Lora fonts are licensed under the SIL Open Font License (`Fonts/OFL.txt`, `Fonts/OFL-Lora.txt`).
