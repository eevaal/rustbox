# RustBox

[Русский](README.md) · **English** · [简体中文](README.zh-CN.md)

RustBox is a [sing-box](https://github.com/SagerNet/sing-box) client for Windows 10 and 11 x64. Import VLESS and Hysteria2 nodes, compare latency, and choose which apps connect directly, use a proxy, or stay offline. The interface is in Russian. This guide includes the labels you’ll see on screen.

**[Download for Windows x64](https://github.com/eevaal/rustbox/releases/latest)** · [First connection](#first-connection) · [Build from source](#development)

## Installation

Open **Assets** on the release page. Both packages include sing-box.

| File | Instructions |
| --- | --- |
| `*-setup.exe` | Run the installer for the current user. It downloads WebView2 if needed. |
| `*-portable.zip` | Extract the entire archive and run `rustbox.exe`. Keep `sing-box.exe` in the same folder. WebView2 is required. |
| `SHA256SUMS.txt` | Run `Get-FileHash .\RustBox_*` in PowerShell and compare the SHA-256 value for your download with the matching entry. |

The packages are unsigned, so Windows SmartScreen may show a warning. The installed and portable editions share the same profile store in LocalAppData.

## First connection

1. Select **Default** or **VPN** and click **Импорт** (Import). Enter a subscription URL or copy your links and choose **Из буфера** (From clipboard).
2. Click **URL Test** to check availability. Select a node by clicking its name.
3. Choose **Proxy** for apps that use the Windows system proxy. For reliable per-app routing, run RustBox as administrator and select **TUN**.

> **Important** — Selecting **Off** or exiting RustBox disables the Windows system proxy. RustBox does not restore your previous proxy settings. After a crash, run `.\rustbox.exe --reset-proxy` from the application folder to disable the proxy.

## Nodes and routing

- Subscriptions support plain text with one link per line and Base64. Prefer HTTPS. **Разовый импорт** (one-time import) discards the URL. **Настройки → Подписки** stores it with Windows DPAPI. Choose manual refresh or an interval from hourly to weekly. RustBox checks the schedule on startup and every minute, including in the tray. Failed updates keep the previous list and retry after 15 minutes when scheduled. Removing a subscription can keep its nodes.
- Star a node to add it to **Избранное** (Favorites) in the app and tray. Unchanged connection settings preserve favorites and traffic on refresh.
- Search by name or tag, filter by group or protocol, hide unavailable nodes, and sort by latency or traffic. The bundled Twemoji Country Flags font displays flags offline.
- **URL Test** checks the filtered list through the Clash API using `https://www.gstatic.com/generate_204`. Click a latency value to test a single node. In **Off** mode, RustBox starts a temporary engine without enabling the system proxy.
- In **Правила → Программы** (Rules → Apps), pick a running process, browse for an executable, or enter an executable name. Full paths take priority over names. Use **direct** to bypass the proxy, **proxy** to use the selected node, or **block** to reject connections.
- **Правила → Маршрутизация** matches domains, suffixes, IPs, CIDR networks, TCP/UDP, ports and ranges. The first enabled match after process rules wins. Use the arrows to reorder rules.
- Click a row in **Соединения** to inspect endpoints, process, transport, start time, matched rule, route and traffic. Quick rules are available when the engine identifies a process.
- **Hot Reload** updates process and destination rules for new connections without restarting sing-box. Choose an individual server for each application in **Правила → Программы**. **Правила → Автовыбор** stores tested HTTPS routes per site and lets you balance new connections by source port across selected servers. Per-node traffic in multi-server mode is sampled and can miss short connections.
- In **Настройки → Сеть**, bind a Windows Wi-Fi or Ethernet network to a profile, enable authenticated LAN sharing, or enable Smart Kill Switch as administrator. Only direct exceptions with full executable paths survive a sidecar failure. Off or exiting RustBox removes the filters. With protection enabled, TUN uses Cloudflare DoH through the primary node for application DNS. Use sharing only on trusted networks because proxy authentication is unencrypted.

## Traffic and settings

- Use **Профиль** at the bottom to switch between the original profile, games, work and browser. Each keeps its own selected node, rules and Auto Failover. Switching restarts an active connection. **Настройки → Профили** copies settings between profiles. **Настройки → Оформление** changes the shared theme and colors.
- **Диагностика** checks the engine, TUN privileges, local API, Windows proxy and URL Test. While connected, RustBox tests the node once a minute or uses Auto Failover results. **Speed Test** measures downloads through the specified node using a separate engine and up to 10 MB from Cloudflare with a 15-second request timeout.

**Трафик** shows the last 60 seconds of download and upload rates, peak speeds, and session totals. Hover to inspect a sample. RustBox keeps sampling once a second in the tray.

- **Auto Failover** runs URL Test at 15-second intervals. After two consecutive failures, RustBox tests up to four other nodes in the same group per round and selects the fastest reachable one. If none respond, checks continue. Switching interrupts connections and preserves session totals.
- Minimizing keeps RustBox on the taskbar. Closing offers a choice between the tray, exit and cancel. **LightWeight Mode** unloads WebView2 only when sending RustBox to the tray. Unsaved input is lost when unloaded.
- **Network Recovery** runs after an engine crash or on the next launch after a RustBox crash. It checks proxy ownership before disabling a stale proxy. For TUN, run as administrator to clear RustBox tunnel DNS settings, leftover tunnel routes, and the Windows DNS cache. To retry manually, choose **Off → Настройки → Восстановить сеть**.

## Updates

From version 0.1.1, click **Обновить** (Update) next to **Журнал** (Log) to check the latest stable release. If a newer version exists, RustBox downloads it, installs it, and restarts automatically in **Off** mode. Upgrade from 0.1.0 manually once.

RustBox verifies the size and SHA-256 against GitHub metadata over HTTPS, saves profiles, stops sing-box, and disables the system proxy. The installed edition runs the NSIS updater automatically. The portable edition needs a writable folder and the original filename `rustbox.exe`. If replacement or launch fails, it attempts to restore the previous files.

## Data and processes

- `model.rs` parses links. `state.rs` stores profiles, groups, selection, and rules in `%LOCALAPPDATA%/app.rustbox.desktop/profiles.dat`, protected by Windows DPAPI for the current user.
- `config.rs` writes a temporary `config.json` containing plaintext credentials and runs `sing-box.exe check -c` before each start. RustBox deletes the credentials file once the engine starts. Local rule files contain domains and program names while connected. A crash may leave it behind. Keep both files private.
- `engine.rs` polls the Clash API on `127.0.0.1` with a random secret. The last 300 log lines stay in memory and may include connection addresses.
- `windows.rs` manages proxy settings and binds the hidden engine process to a Windows Job Object that terminates it when the handle closes.

## Development

React, TypeScript, and Tailwind CSS run in WebView2. Tauri v2 commands connect the UI to Rust for profile storage, process management, and Windows integration.

1. Install Node.js 24, stable Rust MSVC x64, Visual Studio Build Tools with C++ and the Windows SDK, and WebView2.
2. Place [sing-box 1.14.11 for Windows amd64](https://github.com/SagerNet/sing-box/releases/tag/v1.14.11) in `src-tauri/bin/sing-box.exe`. The engine needs Clash API, QUIC, and TUN support.
3. Run `npm ci` and then `npm run tauri dev` at the repository root.

### Checks

```powershell
npm run build
cd src-tauri
cargo check
cargo test
cargo clippy --all-targets -- -D warnings
```

Tests use the local engine to validate both configurations, a local subscription, storage, HTTP forwarding, the Clash API, and process cleanup. They leave the system proxy and TUN routes unchanged.

### Packaging and releases

Run `npm run release` at the repository root after `npm ci`. The script downloads sing-box 1.14.11 if absent, checks its SHA-256, and stops on a mismatch without replacing the local binary. It writes the installer, portable ZIP, and checksums to `release/`. Both packages include licenses and source links in `SOURCES.txt`.

Windows CI checks formatting, types, Cargo targets, Clippy and tests on branch pushes and pull requests. Documentation-only pushes are skipped. A documentation-only PR still reports the required `build` status. CI and Release use distinct Cargo caches and verify sing-box even on cache hits.

Pushing a new version tag triggers [Windows release](https://github.com/eevaal/rustbox/actions/workflows/release.yml). GitHub Actions sets the version in the runner checkout, builds, tests, verifies the ZIP and checksums, and publishes the three files. Tags such as `v1.2.3-rc.1` create prereleases. The installer and ZIP share one Tauri build. Publishing the release does not trigger another build. Choose an unused version for a stable release.

```powershell
git tag -a v1.2.3 -m "RustBox v1.2.3"
git push origin v1.2.3
```

For a build without publishing, use **Actions → Windows release → Run workflow**. Leave `tag` blank to use `tauri.conf.json` or enter a test version. The `windows-x64` artifact is available for 14 days.

## License

RustBox uses the [MIT license](LICENSE). See the [sing-box license](https://github.com/SagerNet/sing-box/blob/v1.14.11/LICENSE) and [third-party credits](src-tauri/licenses/SOURCES.txt).
