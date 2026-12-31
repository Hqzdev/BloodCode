# Windows benchmark · 0.2.0-native

These measurements compare client startup and local server work. The API benchmark also replays a short streamed answer to measure the chat pipeline. No inference speedup is implied.

| Label | Executable |
|---|---|
| `stable` | OpenCode 2.7.0 for Windows x64 |
| `dev` | OpenCode TypeScript service `2.7.0-dev.5e57df87`, built from the [base revision](https://github.com/anomalyco/opencode/commit/5e57df8701866727c9d7ff8ba19d0d2b962d1f28), paired with the same upstream desktop client |
| `rust` | BloodCode Windows x64 with the local Rust service `0.2.0-native` |

All three ran on one Windows 11 x64 PC. The test rotated the order of variants between rounds, used isolated profiles, discarded warm-up attempts and left OS caches intact. Startup timings with a stopped service reuse an initialized profile. A first-ever boot with database creation is recorded separately as `emptyBoot` with a single sample.

## Median elapsed time

| Scenario | Stable (ms) | Dev (ms) | Rust (ms) |
|---|---:|---:|---:|
| First frame, stopped service | 63.19 | 62.44 | 60.79 |
| Data visible, stopped service | 373.35 | 377.55 | 115.08 |
| First frame, running service | 70.57 | 62.03 | 63.01 |
| Data visible, running service | 123.10 | 114.70 | 113.89 |
| Launch to API readiness | 178.59 | 180.07 | 26.26 |
| First file search | 381.66 | 383.54 | 19.23 |
| Repeated search | 1.62 | 1.76 | 0.74 |
| Page of 500 sessions | 9.57 | 11.18 | 4.51 |
| Page of 80 messages | 3.07 | 3.33 | 1.10 |

The README ratios use unrounded values. The desktop timings use Rune's `frame.first.presented` and `content.live` markers across 15 launches per variant and scenario. The service benchmark ran 30 timed iterations per operation against 40 projects, 4,800 sessions, 10,000 messages and a search folder containing 8,000 files. It checked the returned content. Small differences can reflect background load. These tests do not measure frame rate, cloud latency or correctness of generated code.

[Desktop with stopped service](cold.csv) · [Desktop with running service](warm.csv) · [Raw API samples](api.csv) · [API medians and p95](api.json)

## Reproduce

Run from `packages/server-rs` with Node.js 24 on Windows. Substitute the three local build locations. Use fresh output directories for each run. The cold test reuses the desktop copy created by the warm test.

```powershell
$stable = 'C:\bench\OpenCode-2.7.0'
$dev = 'C:\bench\source-build\opencode.exe'
$rust = 'C:\bench\BloodCode'
node scripts/benchmark.mjs "$stable\opencode-cli.exe" $dev "$rust\bloodcode-server.exe" out-api 30
node scripts/desktop.mjs $stable $dev $rust out-warm 15
node scripts/cold.mjs $stable out-warm\desktop $rust out-cold 15
```

## Subagent checks

The public build passed the [dispatch tests](../../../packages/server-rs/scripts/dispatch-check.mjs) against two simulated local provider configurations. Use the commands below with a fresh test folder. The generic variant sets `harness: true` on a model whose ID does not contain Qwen. If the model ignores a requested edit twice, the generic path stops without applying a patch. The Qwen adapter can require a tool on the second attempt.

```powershell
node scripts/dispatch-check.mjs "$rust\bloodcode-server.exe" check-qwen
node scripts/dispatch-check.mjs "$rust\bloodcode-server.exe" check-generic generic
```

Live testing used Qwen3.5-9B Q4_K_M with a single llama.cpp slot and a 16,384-token context. In an earlier five-task development trial, all 11 child sessions completed and 3 of 4 proposed code changes reached a disposable copy. None of the five tasks met every acceptance criterion. Agent completion does not imply a correct patch. Inspect diffs and run project tests before merging.
