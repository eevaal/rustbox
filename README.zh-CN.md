# RustBox

[Русский](README.md) · [English](README.en.md) · **简体中文**

RustBox 是适用于 Windows 10 和 11 x64 的 [sing-box](https://github.com/SagerNet/sing-box) 客户端。你可以导入 VLESS 和 Hysteria2 节点、比较延迟，并为每个应用选择直连、代理或阻止联网。软件界面目前使用俄语，本文保留了按钮的俄文原名，方便对照操作。

**[下载 Windows x64 版](https://github.com/eevaal/rustbox/releases/latest)** · [首次连接](#首次连接) · [从源码构建](#开发环境)

## 安装

在发布页展开 **Assets**。安装版和便携版都已包含 sing-box。

| 文件 | 使用方法 |
| --- | --- |
| `*-setup.exe` | 运行安装程序，仅为当前用户安装。如果系统缺少 WebView2，安装程序会联网下载。 |
| `*-portable.zip` | 完整解压后运行 `rustbox.exe`。请将 `sing-box.exe` 保留在同一目录中。系统需要安装 WebView2。 |
| `SHA256SUMS.txt` | 在下载目录中打开 PowerShell，运行 `Get-FileHash .\RustBox_*`，将下载文件的 SHA-256 与清单中的对应值进行比对。 |

安装包没有数字签名，Windows SmartScreen 可能会显示警告。安装版和便携版共用 LocalAppData 中的配置数据。

## 首次连接

1. 选择 **Default** 或 **VPN** 分组，点击 **Импорт**（导入）。输入订阅地址，或先复制节点链接，再点击 **Из буфера**（从剪贴板导入）。
2. 点击 **URL Test** 检查节点是否可用。点击节点名称选中节点。
3. 对于遵循 Windows 系统代理设置的应用，选择 **Proxy**。如果需要按应用分流，建议以管理员身份运行 RustBox 并开启 **TUN**。

> **注意** — 切换到 **Off** 或退出 RustBox 会关闭 Windows 系统代理，不会恢复之前的代理设置。如果程序异常退出，可在程序目录中运行 `.\rustbox.exe --reset-proxy` 关闭代理。

## 节点与分流

- 订阅支持每行一个链接的纯文本和 Base64。建议使用 HTTPS。**Разовый импорт**（一次性导入）不会保存地址。**Настройки → Подписки** 使用 Windows DPAPI 加密保存订阅地址，可手动刷新或设置每小时至每周自动更新。启动时和运行期间每分钟检查一次计划，最小化后仍然有效。自动更新失败时保留原列表并在 15 分钟后重试。删除订阅时可保留节点。
- 点击星标即可将节点加入应用和托盘中的 **Избранное**（收藏）。更新订阅时，连接参数未变的节点会保留星标和流量。
- 可以按名称或标签搜索，按分组或协议筛选，隐藏不可用节点，并按延迟或流量排序。内置的 Twemoji Country Flags 字体可离线显示国旗表情。
- **URL Test** 通过 Clash API 向 `https://www.gstatic.com/generate_204` 发起请求，测试筛选后的节点。点击延迟值可单独测试一个节点。在 **Off** 模式下，RustBox 会临时启动内核，不会开启系统代理。
- 在 **Правила → Программы**（规则 → 应用程序）中，可选择运行中的进程、浏览可执行文件或手动输入文件名。完整路径规则优先于文件名规则。**direct** 表示直连，**proxy** 表示通过所选节点连接，**block** 表示阻止连接。
- **Правила → Маршрутизация** 支持域名、子域名、IP、CIDR、TCP/UDP、端口和端口范围。程序规则优先，其余规则按顺序匹配第一条启用的规则。用箭头调整顺序。
- 在 **Соединения**（连接）中点击一行，即可查看进程、地址、协议、开始时间、命中规则、路由和流量。如果内核识别出进程，即可为该进程快速添加规则。
- 修改程序和路由规则后，新连接自动使用新规则，无需重启内核。可在 **Правила → Программы** 为各程序指定节点，在 **Правила → Автовыбор** 保存网站的可用 HTTPS 路由，或按源端口在多个节点之间分配新连接。多节点模式的流量按连接采样，可能遗漏短连接。
- 在 **Настройки → Сеть** 中，可绑定 Wi-Fi 或以太网配置，启用需要身份验证的局域网代理，或以管理员身份启用 Smart Kill Switch。内核异常退出后，只有指定完整路径的直连程序可绕过保护。选择 Off 或退出 RustBox 会移除过滤器。保护开启时，TUN 通过主节点使用 Cloudflare DoH 解析应用程序的 DNS 请求。代理身份验证未加密，请仅在可信网络中启用共享。

## 流量与设置

- 在底部的 **Профиль** 中选择默认、游戏、工作或浏览器配置。各配置单独保存所选节点、规则和 Auto Failover。切换时会重启当前连接。可在 **Настройки → Профили** 复制配置，在 **Настройки → Оформление** 更改通用主题和颜色。
- **Диагностика** 检查内核、TUN 权限、本地 API、系统代理和 URL Test 结果。连接期间每分钟自动测试一次，也可复用 Auto Failover 的结果。**Speed Test** 通过单独的内核和指定的节点从 Cloudflare 下载最多 10 MB 数据来测量速度，请求超时为 15 秒。

**Трафик**（流量）显示最近 60 秒的下载和上传速度、峰值及本次会话的流量。将鼠标悬停在曲线上可查看采样值。最小化到托盘后，RustBox 仍会每秒采样一次。

- **Auto Failover** 每隔 15 秒通过 URL Test 检查当前节点。连续两次失败后，每轮最多测试同组的四个备用节点，选择其中延迟最低的可用节点。如果没有可用节点，将继续检查。切换时会中断现有连接，但保留会话统计数据。
- 最小化时窗口保留在任务栏。点击关闭按钮可选择最小化到托盘、退出或取消。**LightWeight Mode** 只在选择托盘时卸载 WebView2，未保存的输入会丢失。
- **Network Recovery** 在内核崩溃后或 RustBox 异常退出后再次启动时运行。清除残留代理前会核对代理地址。针对 TUN，请以管理员身份运行，以重置 RustBox 隧道的 DNS 设置、删除残留的隧道路由并清空 Windows DNS 缓存。手动重试请选择 **Off → Настройки → Восстановить сеть**。

## 应用内更新

从 0.1.1 版开始，点击 **Журнал**（日志）旁的 **Обновить**（更新）即可检查最新稳定版。如果有新版本，RustBox 会立即下载、安装并自动重启。重启后处于 **Off** 模式。从 0.1.0 升级时需要先手动安装一次。

RustBox 通过 HTTPS 获取 GitHub 发布信息，核对文件大小和 SHA-256，然后保存配置、停止 sing-box 并关闭系统代理。安装版自动运行 NSIS 更新程序。便携版需要对所在目录有写入权限，请保留文件名 `rustbox.exe`。如果文件替换或启动失败，便携版会尝试恢复原有文件。

## 数据与进程

- `model.rs` 解析链接。`state.rs` 将节点、分组、当前选择和规则保存到 `%LOCALAPPDATA%/app.rustbox.desktop/profiles.dat`，并使用 Windows DPAPI 为当前用户保护这些数据。
- `config.rs` 生成含有明文凭据的临时文件 `config.json`，每次启动内核前都会执行 `sing-box.exe check -c`。启动成功后删除该文件，异常退出后可能残留。运行期间本地规则文件会包含域名和程序名。请勿公开这两个文件。
- `engine.rs` 使用随机密钥访问 `127.0.0.1` 上的 Clash API。内存中保留最近 300 行日志，其中可能包含连接地址。
- `windows.rs` 管理系统代理，并将无控制台窗口的内核进程绑定到 Windows Job Object。关闭句柄时，系统会终止该进程。

## 开发环境

界面使用 React、TypeScript 和 Tailwind CSS，在 WebView2 中运行。前端通过 Tauri v2 命令调用 Rust 后端，管理配置、进程和 Windows 设置。

1. 安装 Node.js 24、稳定版 Rust MSVC x64、带 C++ 工具和 Windows SDK 的 Visual Studio Build Tools，以及 WebView2。
2. 下载 [Windows amd64 版 sing-box 1.14.11](https://github.com/SagerNet/sing-box/releases/tag/v1.14.11)，将可执行文件放到 `src-tauri/bin/sing-box.exe`。内核需要支持 Clash API、QUIC 和 TUN。
3. 在仓库根目录依次运行 `npm ci` 和 `npm run tauri dev`。

### 检查与测试

```powershell
npm run build
cd src-tauri
cargo check
cargo test
cargo clippy --all-targets -- -D warnings
```

测试使用本地 sing-box 验证两种模式的配置、本地订阅、数据存储、HTTP 转发、Clash API 和进程清理。测试不会启用系统代理或修改 TUN 路由。

### 打包与发布

在仓库根目录运行 `npm ci` 后执行 `npm run release`。如果本地没有 sing-box，脚本会下载官方 1.14.11 版并校验 SHA-256。如果校验失败，脚本会停止并保留本地文件。安装程序、便携版 ZIP 和校验文件会生成在 `release/` 目录下。两种软件包均包含许可证和列出源码链接的 `SOURCES.txt`。

Windows CI 在推送分支和提交拉取请求时检查格式、类型、Cargo 目标、Clippy 和测试。仅修改文档的推送会跳过检查，文档类拉取请求仍会报告必需的 `build` 状态。CI 和发布任务分别缓存 Cargo 依赖，即使缓存命中也会验证 sing-box。

推送新的版本标签会触发 [Windows release](https://github.com/eevaal/rustbox/actions/workflows/release.yml)。GitHub Actions 在构建环境中设置版本号，完成构建、测试、ZIP 和 SHA-256 校验后发布三个文件。`v1.2.3-rc.1` 这样的标签会创建预发布版本。安装包和 ZIP 共用一次 Tauri 构建。发布 Release 不会再次触发构建。发布稳定版时，请选择尚未使用的版本号。

```powershell
git tag -a v1.2.3 -m "RustBox v1.2.3"
git push origin v1.2.3
```

如需仅构建而不发布，请选择 **Actions → Windows release → Run workflow**。留空 `tag` 时使用 `tauri.conf.json` 中的版本号，也可填入测试版本号。构建产物 `windows-x64` 保留 14 天。

## 许可证

RustBox 使用 [MIT 许可证](LICENSE)。另请参阅 [sing-box 许可证](https://github.com/SagerNet/sing-box/blob/v1.14.11/LICENSE) 和 [第三方组件说明](src-tauri/licenses/SOURCES.txt)。
