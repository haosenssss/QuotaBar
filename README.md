<div align="center">

<img src="docs/icon.png" width="104" alt="">

# QuotaBar

**See what is left of every AI subscription, and when it resets.**<br>
Nine services, any number of accounts, one macOS menu bar panel.

[**Download**](https://github.com/haosenssss/QuotaBar/releases/latest) &nbsp;·&nbsp; [Install](#install) &nbsp;·&nbsp; [Privacy](#privacy) &nbsp;·&nbsp; [Build](#build)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/hero-dark.png">
  <img src="docs/hero-light.png" width="860" alt="The Quota panel with remaining limits and countdowns, next to the Usage panel with a six-month heatmap. Example data.">
</picture>

<br><br>

<table>
  <tr>
    <td align="center" width="280"><img src="docs/sources/claude.png" width="44" alt=""><br><b>Claude Code</b><br><sub>5-hour · weekly</sub><br><sub>Browser sign-in</sub></td>
    <td align="center" width="280"><img src="docs/sources/codex.png" width="44" alt=""><br><b>Codex</b><br><sub>5-hour · weekly</sub><br><sub>Browser sign-in</sub></td>
    <td align="center" width="280"><img src="docs/sources/gemini.png" width="44" alt=""><br><b>Gemini</b> (Antigravity)<br><sub>5-hour · weekly</sub><br><sub>Browser sign-in</sub></td>
  </tr>
  <tr>
    <td align="center"><img src="docs/sources/kimi.png" width="44" alt=""><br><b>Kimi Code</b><br><sub>5-hour · weekly · monthly</sub><br><sub>API key</sub></td>
    <td align="center"><img src="docs/sources/openCodeGo.png" width="44" alt=""><br><b>OpenCode Go</b><br><sub>5-hour · weekly · monthly</sub><br><sub>API key</sub></td>
    <td align="center"><img src="docs/sources/glm.png" width="44" alt=""><br><b>GLM</b><br><sub>5-hour · weekly</sub><br><sub>Z.ai API key</sub></td>
  </tr>
  <tr>
    <td align="center"><img src="docs/sources/miniMax.png" width="44" alt=""><br><b>MiniMax</b><br><sub>5-hour · weekly</sub><br><sub>Token Plan key</sub></td>
    <td align="center"><img src="docs/sources/deepSeek.png" width="44" alt=""><br><b>DeepSeek</b><br><sub>Balance</sub><br><sub>API key</sub></td>
    <td align="center"><img src="docs/sources/openRouter.png" width="44" alt=""><br><b>OpenRouter</b><br><sub>Balance</sub><br><sub>API key</sub></td>
  </tr>
</table>

</div>

## At a glance

- **Menu bar:** two bars for the 5-hour and weekly limits you used last, and a red dot when an account could not be updated for 30 minutes.
- **Colors:** every bar moves from green over yellow and orange to red as its limit runs out.
- **Panel:** hover to look, click to keep it open, click a card's age to refresh it.
- **Accounts:** several per service, side by side. Adding one never touches the sign-in you already use.
- **Usage:** six months of tokens per day and model, cache reads included, read from the local logs of Claude Code, Codex, `agy`, Gemini CLI, OpenCode and pi.
- **Refresh:** every 5 to 30 minutes, slower the less you look, or only when you open the panel.

## Install

1. [Download](https://github.com/haosenssss/QuotaBar/releases/latest) the zip for your Mac: `arm64` for Apple silicon, `x86_64` for Intel. macOS 14 or later.
2. Move `QuotaBar.app` to Applications and open it. It is not notarized by Apple, so macOS blocks it once: choose **Open Anyway** in System Settings > Privacy & Security.
3. Open **Settings** in the panel and click **Add account**. Claude Code, Codex and Gemini need their official CLI: `claude`, `codex` or `agy`.

After an update, macOS may ask for access to your saved keys. Choose **Always Allow**.

## Privacy

| Data | What happens to it |
|:--|:--|
| **Sign-ins** | The official CLIs sign in, renew and query. QuotaBar never reads a token. |
| **API keys** | Stored only in the macOS keychain. Never written to a file, an argument or a log. **Copy** in Settings puts one on the clipboard for 60 seconds, marked as confidential and kept off your other devices. |
| **Queries** | Go from your Mac straight to each service, through a pinned and checksum-verified [ai-usagebar](https://github.com/akitaonrails/ai-usagebar), or OpenCode's [documented address](https://opencode.ai/docs/go). |
| **Telemetry** | None. There is no server. |

## Build

Needs the Xcode Command Line Tools (Swift 6) and [Rust](https://rustup.rs) 1.88 or later. Installs into `/Applications`.

```bash
git clone https://github.com/haosenssss/QuotaBar.git && cd QuotaBar && ./build.sh
```

`Sources/QuotaKit` is the SwiftUI app. `core` is a small Rust program that queries, merges and stores the readings, then exits. `swift test` and `cargo test --manifest-path core/Cargo.toml` use fake CLIs and contact no service.

## License

[MIT](LICENSE). Bundled: Poppins and Lora (SIL Open Font License), ai-usagebar (MIT). Logos from [Simple Icons](https://simpleicons.org) (CC0).

QuotaBar is independent and not endorsed by any service above. Names and logos belong to their owners.
