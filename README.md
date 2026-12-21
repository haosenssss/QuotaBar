# QuotaBar

A macOS menu bar app that shows how much of your AI subscriptions is left, and when each limit resets.

<p>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/quota-dark.png">
    <img src="docs/quota-light.png" width="372" alt="Quota tab with Claude, Gemini, Kimi Code, OpenCode Go, GLM, MiniMax, DeepSeek and OpenRouter">
  </picture>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/usage-dark.png">
    <img src="docs/usage-light.png" width="372" alt="Usage tab with a six-month heatmap and tokens per model">
  </picture>
</p>

*Example data.*

## Sources

| Source | Shows | Sign in with |
|---|---|---|
| Claude Code | 5-hour, weekly | The `claude` CLI |
| Gemini (Antigravity) | 5-hour, weekly | The `agy` CLI, several Google accounts |
| Kimi Code | 5-hour, weekly, monthly | API key |
| OpenCode Go | 5-hour, weekly, monthly | API key |
| GLM (z.ai) | 5-hour, weekly | API key |
| MiniMax | 5-hour, weekly | Token Plan subscription key |
| DeepSeek, OpenRouter | Balance | API key |

Every key source takes any number of keys.

## Use

- Hover the menu bar icon to look, click it to keep the panel open, click a card's age to refresh.
- **Add account** in the panel adds a Google account or an API key.
- The **Usage** tab counts tokens per day and model from the local logs of Claude Code, Codex, `agy`, Gemini CLI, OpenCode and pi. Nothing is uploaded.
- By default quota is refreshed in the background every 5 to 30 minutes, depending on how recently you opened the panel. Settings can limit this to when the panel opens.

## Privacy and security

- QuotaBar never reads, stores or sends OAuth tokens. Claude and Gemini quota comes from their official CLIs.
- Each extra Gemini account is signed in by `agy` in a folder of its own, so your existing sign-in is not touched.
- API keys are stored only in the macOS keychain. They reach the query through standard input and its environment, never a file, an argument or a log.
- API key sources are queried by a pinned, checksum-verified release of [ai-usagebar](https://github.com/akitaonrails/ai-usagebar). OpenCode Go is queried at its [documented usage address](https://opencode.ai/docs/go).
- There is no telemetry and no server.

## Install

1. Download the zip for your Mac from [Releases](https://github.com/haosenssss/QuotaBar/releases/latest): `arm64` for Apple silicon, `x86_64` for Intel. macOS 14 or later.
2. Unzip it and move `QuotaBar.app` to Applications.
3. Open it. The app is not notarized by Apple, so macOS blocks it once: choose **Open Anyway** in System Settings > Privacy & Security.

After an update macOS may ask once more for access to your saved keys. Choose **Always Allow**.

### Build it yourself

You need the Xcode Command Line Tools (Swift 6) and [Rust](https://rustup.rs) 1.88 or later.

```bash
git clone https://github.com/haosenssss/QuotaBar.git
cd QuotaBar
./build.sh
```

This installs `QuotaBar.app` into `/Applications`, replacing an older copy.

## Develop

- `Sources/QuotaKit`: the SwiftUI app. `core`: a small Rust program that queries, merges and stores the readings, then exits.
- `swift test` and `cargo test --manifest-path core/Cargo.toml` run the tests. They use fake CLIs and made-up keys and contact no service.

## License

MIT, see [LICENSE](LICENSE). The bundled Poppins and Lora fonts are under the SIL Open Font License (`Fonts/OFL.txt`, `Fonts/OFL-Lora.txt`). The bundled ai-usagebar is MIT licensed (`Licenses/ai-usagebar.txt`).

QuotaBar is an independent project, not affiliated with or endorsed by any of the services above. Their names and logos belong to their owners and are used only to identify them.
