<p align="center"><img src="packages/desktop/apps/desktop/assets/bloodcode/app.png" width="84" alt="BloodCode icon"></p>
<h1 align="center">BloodCode</h1>
<p align="center">A native coding assistant for Windows and Apple Silicon Macs with a Rust server, a Rune desktop client and local LLM subagents.</p>
<p align="center"><a href="https://github.com/Hqzdev/BloodCode/releases/download/v0.6.0-native/BloodCode-0.6.0-native-Windows-x64.zip"><strong>Download for Windows x64</strong></a> · <a href="https://github.com/Hqzdev/BloodCode/releases/download/v0.5.0-macos-arm64/BloodCode-0.5.0-native-macOS-arm64.zip"><strong>Download for macOS 15+ · Apple Silicon (preview)</strong></a> · <a href="https://github.com/Hqzdev/BloodCode/blob/macos-port/MACOS.md">Mac installation</a> · <a href="README.ru.md">Русский</a> · <a href="docs/bloodcode/benchmarks/windows-0.5/README.md">Benchmarks</a> · <a href="LICENSE">MIT</a></p>

BloodCode is an independent rework of [OpenCode](https://github.com/anomalyco/opencode/tree/5e57df8701866727c9d7ff8ba19d0d2b962d1f28). Ask a question, inspect a project, or send a change through **Agents**. The server assigns the work, collects a shared diff and asks before writing files by default.

![BloodCode desktop in dark mode, with a local model selected](docs/bloodcode/desktop.png)

## What changed

- **Native server.** The Windows app uses Rust, Tokio, Axum and SQLite with WAL. Indexed file search and paged history cut the time spent finding code and reopening sessions. The packaged app starts without Bun or Node.js.
- **Rune desktop.** The server starts off the UI thread. BloodCode adds a red theme, Manrope, rounded messages and code blocks, and animated controls.
- **Agent coordination.** The server creates separate child sessions, limits their roles and file scope, and checks the revision before applying a patch. Open a child card to inspect its work.
- **Local model support.** Small models get focused file excerpts, role-specific instructions and retries for malformed tool calls. The chat distinguishes proposed changes, saved files and checks that actually ran.

## Performance on Windows

**BloodCode 0.5.0 with Blood recorded a lower median time than OpenCode 2.7.0 in all 16 tests** on one Windows x64 PC. The first search across 8,000 files took **19.10 ms** versus **374.48 ms**. With the server running, window content appeared in **119.52 ms** versus **123.14 ms**.

![Median time in 16 Windows tests. BloodCode led by 1.02× to 19.61×.](docs/bloodcode/benchmarks/windows-0.5/median.en.svg)

Each row compares 15 timed runs per app. Shorter bars mean less time. Speedups use unrounded values. The tests used development builds of BloodCode and a fixed simulated chat response. They do not measure model generation, answer quality or macOS performance.

<details>
<summary>Slowest run in each test (p95 with 15 samples)</summary>

![95th percentile for each of the 16 timing comparisons](docs/bloodcode/benchmarks/windows-0.5/p95.en.svg)

</details>

<details>
<summary>First launch, CPU time and server memory · 7 single observations</summary>

![First launch, CPU time and four memory measurements for the two server processes](docs/bloodcode/benchmarks/windows-0.5/single.en.svg)

After the read tests, server working sets were **15.07 MiB** for BloodCode and **298.60 MiB** for OpenCode. These snapshots exclude the desktop, child processes and the model. OC / BC divides the OpenCode reading by the BloodCode reading.

</details>

[Tables](docs/bloodcode/benchmarks/windows-0.5/results.en.md) · [Raw samples and methodology](docs/bloodcode/benchmarks/windows-0.5/README.md) · [Earlier 0.2.0 results](docs/bloodcode/benchmarks/README.md)

## Get started

1. Download the [Windows release](https://github.com/Hqzdev/BloodCode/releases/latest), verify its SHA-256 and extract the entire ZIP. This experimental build has no Windows Authenticode signature.
2. Start a local OpenAI-compatible server with tool support. The included preset expects `qwen3.5-9b` at `http://127.0.0.1:11434/v1`. The archive does not include inference software or model weights.
3. Run `Start-Team-Qwen.cmd`, open a project and click the mode name below the input.

### Chat history and projects

Starting with 0.4, each built-in profile has a separate folder under `%LOCALAPPDATA%\BloodCode Backups`. For the default profile, open `%LOCALAPPDATA%\BloodCode Backups\BloodCode`. BloodCode keeps three verified generations of chats, attachments, project references, preferences, window state and files in built-in projects.

After reinstalling, use the same launcher and Windows account. If the main database is missing, BloodCode checks the backups and restores missing files from the newest valid one before opening the chat. Existing files are preserved. Keep external repositories at their original paths. External source trees and credentials held by Windows are outside the backup.

Backups live on this machine and may contain sensitive information. Save them separately before replacing a drive or reinstalling Windows. [How to verify a backup](packages/server-rs/README.md#резервные-копии-профиля)

### Updates from GitHub Releases

On 0.2, extract the [new build](https://github.com/Hqzdev/BloodCode/releases/latest) once into a writable folder. Close the previous client and stop its service. Start the same profile from the new folder.

From 0.3 onward, BloodCode checks for stable releases at startup and every 15 minutes. It downloads the new version in the background. Finish active tasks, close terminals and choose **Install and restart** when prompted. You can check manually from the menu or disable automatic checks in settings.

The client verifies the signed release metadata and the archive's SHA-256. Only packaged files are replaced. Settings and conversation history stay in your profile. [Release procedure](packages/server-rs/README.md#выпуск-обновления)

### Modes and reasoning

Select the mode name under the input to switch for your next message. The selected model and reasoning level stay the same.

| Mode | Behavior |
|:---|:---|
| **Agents** | Delegates local project work to subagents. The patch is reviewed before application. |
| **Build** | A single assistant answers questions, edits files and runs commands according to your approval setting. |
| **Plan** | Reads the project and proposes steps without editing files. |

Click the lightning bolt and move the slider to **Light**, **Medium** (default), **High**, **Very High** or **Ultra**. Click the model name below the level to change models. Subagents inherit the selection.

The level changes task instructions and sets a per-call output ceiling between 1,024 and 4,096 tokens. Context and task budgets can lower it. On compatible local Qwen models with the harness enabled, Light disables thinking, Medium selects it automatically, and High or above enables it. Native reasoning support varies by model.

### PC access

Click the lock beside the lightning bolt to select PC access for the current chat.

- **Ask for permission** asks before file operations and commands by default.
- **Approve for me** allows ordinary project reads and searches. Writes to disk, commands and external tools still require approval.
- **Full access** allows available tools to run without individual prompts. In Build, commands can modify files and use the network with your Windows account permissions. Use only for trusted tasks. Plan remains read-only and subagent scope limits still apply.

The choice applies to new messages in this chat and resets when the app restarts. Stop an active task before revoking its access.

For a two-file change, give two existing relative paths and say **both files**. For example, `Update both files src/format.ts and src/label.ts to display empty values as an em dash.` Each implementer gets one file. A reviewer sees the joint diff. The current local scheduler runs up to three child sessions sequentially. A review is a model opinion. Run your tests separately in Build.

### Other LLMs

The dispatcher works across **compatible local LLMs**. For a different model, edit `%LOCALAPPDATA%\BloodCode-Team-Qwen\config\bloodcode\bloodcode.json` after the first launch. Start from the [sample configuration](packages/server-rs/scripts/qwen.example.json). Set the exact model ID in both `model` and `provider.local.models`, set the provider URL and enable `"harness": true` on that model. Close the window, run `.\Stop-BloodCode.ps1 -TeamProfile` in PowerShell from the extracted folder, then restart the launcher.

- Delegation requires a loopback endpoint and an OpenAI-compatible API. Native tool calls are preferred. The optional `"tools": false` adapter requires strict JSON responses.
- Live testing used **Qwen3.5-9B**. A simulated non-Qwen provider also passed the delegation tests. Forced tool choice on retry is Qwen-specific. Model behavior and task accuracy vary.
- With remote providers and for simple questions, Agents answers directly.

## Build from source

Use Windows x64, PowerShell 7, Rust MSVC, Visual Studio Build Tools, Windows SDK, Node.js 24, Zig and Ghostty. Follow the [desktop setup](packages/desktop/README.md) and [native server build notes](packages/server-rs/README.md). From the repository root run

```powershell
pwsh -File .\packages\server-rs\scripts\build.ps1 -Destination .\dist\BloodCode
```

[Server limitations](packages/server-rs/README.md) · [Agent internals](packages/server-rs/AGENTS-IMPLEMENTATION.md) · [Contributing](CONTRIBUTING.md) · [Third-party notices](packages/desktop/THIRD_PARTY_NOTICES.md)

This repository publishes a standalone source snapshot based on OpenCode commit `5e57df87`, including upstream packages and licenses. The Windows build uses `packages/server-rs` and `packages/desktop`. Upstream release workflows are excluded.
