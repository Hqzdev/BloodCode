<p align="center"><img src="packages/desktop/apps/desktop/assets/bloodcode/app.png" width="84" alt="BloodCode icon"></p>
<h1 align="center">BloodCode</h1>
<p align="center">A native Windows coding assistant with a Rust server, a Rune desktop client and local LLM subagents.</p>
<p align="center"><a href="https://github.com/Hqzdev/BloodCode/releases/download/v0.4.0-native/BloodCode-0.4.0-native-Windows-x64.zip"><strong>Download for Windows x64</strong></a> · <a href="README.ru.md">Русский</a> · <a href="docs/bloodcode/benchmarks/README.md">Benchmarks</a> · <a href="LICENSE">MIT</a></p>

BloodCode is an independent rework of [OpenCode](https://github.com/anomalyco/opencode/tree/5e57df8701866727c9d7ff8ba19d0d2b962d1f28). Ask a question, inspect a project, or send a change through **AGENTS**. The server assigns the work, collects a shared diff and requests your approval before writing files.

![BloodCode desktop in dark mode, with a local model selected](docs/bloodcode/desktop.png)

## What changed

- **Native server.** The Windows app uses Rust, Tokio, Axum and SQLite with WAL. Indexed file search and paged history cut the time spent finding code and reopening sessions. The packaged app starts without Bun or Node.js.
- **Rune desktop.** The server starts off the UI thread. BloodCode adds a red theme, Manrope, rounded messages and code blocks, and animated controls.
- **Agent coordination.** The server creates separate child sessions, limits their roles and file scope, and checks the revision before applying a patch. Open a child card to inspect its work.
- **Local model support.** Small models get focused file excerpts, role-specific instructions and retries for malformed tool calls. The chat distinguishes proposed changes, saved files and checks that actually ran.

## Performance on Windows

On the same machine, the **median time to show project data** dropped from **373 ms to 115 ms** when the server had to start. The first file search took **19 ms instead of 382 ms**. These are measurements of the app and server, separate from model generation.

| Median elapsed time | OpenCode 2.7.0 | BloodCode 0.2.0-native | Speedup |
|:---|---:|---:|---:|
| Project data visible, server stopped | 373.35 ms | 115.08 ms | 3.24× |
| Server process to `/api/info` | 178.59 ms | 26.26 ms | 6.80× |
| First search across 8,000 files | 381.66 ms | 19.23 ms | 19.85× |
| List 500 of 4,800 sessions | 9.57 ms | 4.51 ms | 2.12× |
| Read 80 of 10,000 messages | 3.07 ms | 1.10 ms | 2.80× |
| Project data visible, server running | 123.10 ms | 113.89 ms | 1.08× |

There were 15 launches per desktop scenario and 30 timed samples per API operation. Results vary by workload. [Full measurements, TypeScript baseline, methodology and limitations](docs/bloodcode/benchmarks/README.md).

## Get started

1. Download the [Windows release](https://github.com/Hqzdev/BloodCode/releases/tag/v0.4.0-native), verify its SHA-256 and extract the entire ZIP. This experimental build has no Windows Authenticode signature.
2. Start a local OpenAI-compatible server with tool support. The included preset expects `qwen3.5-9b` at `http://127.0.0.1:11434/v1`. The archive does not include inference software or model weights.
3. Run `Start-Team-Qwen.cmd`, open a project and click the agent name below the composer. Select **AGENTS · Разработка** to delegate coding work. For a regular chat, choose Build.

### Chat history and projects

Starting with 0.4, each built-in profile has a separate folder under `%LOCALAPPDATA%\BloodCode Backups`. For the default profile, open `%LOCALAPPDATA%\BloodCode Backups\BloodCode`. BloodCode keeps three verified generations of chats, attachments, project references, preferences, window state and files in built-in projects.

After reinstalling, use the same launcher and Windows account. If the main database is missing, BloodCode checks the backups and restores missing files from the newest valid one before opening the chat. Existing files are preserved. Keep external repositories at their original paths. External source trees and credentials held by Windows are outside the backup.

Backups live on this machine and may contain sensitive information. Save them separately before replacing a drive or reinstalling Windows. [How to verify a backup](packages/server-rs/README.md#резервные-копии-профиля)

### Updates from GitHub Releases

On 0.2, extract the [new build](https://github.com/Hqzdev/BloodCode/releases/latest) once into a writable folder. Close the previous client and stop its service. Start the same profile from the new folder.

From 0.3 onward, BloodCode checks for stable releases at startup and every 15 minutes. It downloads the new version in the background. Finish active tasks, close terminals and choose **Install and restart** when prompted. You can check manually from the menu or disable automatic checks in settings.

The client verifies the signed release metadata and the archive's SHA-256. Only packaged files are replaced. Settings and conversation history stay in your profile. [Release procedure](packages/server-rs/README.md#выпуск-обновления)

### Pick a workflow

| Mode | What the subagents do |
|:---|:---|
| **AGENTS · Разработка** (development) | Locate the relevant code if needed, stage a draft, then review the combined diff. You decide whether to apply it. |
| **AGENTS · Исследование** (research) | Trace the implementation and have a second agent check the conclusions. Read-only. |
| **AGENTS · Проверка** (review) | Examine callers and tests, then look for concrete defects and missing cases. Read-only. |

For a two-file change, give two existing relative paths and say **both files**. For example, `Update both files src/format.ts and src/label.ts to display empty values as an em dash.` Each implementer gets one file. A reviewer sees the joint diff. The current local scheduler runs up to three child sessions sequentially. A review is a model opinion. Run your tests separately in Build.

### Other LLMs

The dispatcher works across **compatible local LLMs**. For a different model, edit `%LOCALAPPDATA%\BloodCode-Team-Qwen\config\bloodcode\bloodcode.json` after the first launch. Start from the [sample configuration](packages/server-rs/scripts/qwen.example.json). Set the exact model ID in both `model` and `provider.local.models`, set the provider URL and enable `"harness": true` on that model. Close the window, run `.\Stop-BloodCode.ps1 -TeamProfile` in PowerShell from the extracted folder, then restart the launcher.

- AGENTS requires a loopback endpoint and an OpenAI-compatible API. Native tool calls are preferred. The optional `"tools": false` adapter requires strict JSON responses.
- Live testing used **Qwen3.5-9B**. A simulated non-Qwen provider also passed the delegation tests. Forced tool choice on retry is Qwen-specific. Model behavior and task accuracy vary.
- Built-in remote providers can be used in regular chat with appropriate credentials. The current team modes reject remote endpoints.

## Build from source

Use Windows x64, PowerShell 7, Rust MSVC, Visual Studio Build Tools, Windows SDK, Node.js 24, Zig and Ghostty. Follow the [desktop setup](packages/desktop/README.md) and [native server build notes](packages/server-rs/README.md). From the repository root run

```powershell
pwsh -File .\packages\server-rs\scripts\build.ps1 -Destination .\dist\BloodCode
```

[Server limitations](packages/server-rs/README.md) · [Agent internals](packages/server-rs/AGENTS-IMPLEMENTATION.md) · [Contributing](CONTRIBUTING.md) · [Third-party notices](packages/desktop/THIRD_PARTY_NOTICES.md)

This repository publishes a standalone source snapshot based on OpenCode commit `5e57df87`, including upstream packages and licenses. The Windows build uses `packages/server-rs` and `packages/desktop`. Upstream release workflows are excluded.
