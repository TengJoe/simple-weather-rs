# 简约天气（SimpleWeather RS）

[English](README.md) | 简体中文

[![CI](https://github.com/TengJoe/simple-weather-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/TengJoe/simple-weather-rs/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/TengJoe/simple-weather-rs?style=flat-square&color=0969DA)](https://github.com/TengJoe/simple-weather-rs/releases/latest)
[![GNOME Shell 46–51](https://img.shields.io/badge/GNOME_Shell-46--51-4A86CF?style=flat-square)](#安装)
[![Rust](https://img.shields.io/badge/Rust-weatherctl-DEA584?style=flat-square)](#命令行)
[![License](https://img.shields.io/badge/license-GPL--3.0--or--later-6E7781?style=flat-square)](LICENSE)

零驻留 Rust 天气后端（`weatherctl`）+ GNOME Shell **46–51** 顶栏弹出面板扩展，灵感来自
[SimpleWeather](https://github.com/romanlefler/SimpleWeather)。

systemd 用户级 `oneshot` 定时器把天气拉取到缓存文件后立即退出——**没有任何常驻进程**。
扩展只读这个缓存，仅在缓存过期或你手动刷新时才异步唤起一次 `weatherctl`。

![简约天气 SimpleWeather RS — 深浅双主题预览](docs/screenshots/promo-cover.png)

<details>
<summary>查看深色 / 浅色完整桌面截图</summary>

| 深色模式（简体中文 · 和风天气） | 浅色模式（English · Open-Meteo &amp; NOAA） |
|---|---|
| ![深色弹出面板](docs/screenshots/popover-dark.png) | ![浅色弹出面板](docs/screenshots/popover-light.png) |

</details>

## 特性

- **数据源** — Open-Meteo（默认，免密钥）、和风天气 QWeather（可选，需自备 Key）。
  中国大陆自动用最近的**中央气象台（NMC）地面观测站**校准当前实况。
- **配额硬熔断** — 本地按自然月计数，达到上限（默认 40,000 次）后物理拦截和风请求并
  自动降级到免费的 Open-Meteo · NMC，**绝不可能产生超额账单**。
- **预警** — 官方气象预警横幅 + 五类自动判定（危险天气码、降水概率、阵风、AQI、骤降）。
  点击桌面通知可直接下拉打开面板。
- **界面** — 2×2 十字对齐网格、指标量纲条、逐小时温度曲线、7 日温度区间条、
  中英文双语（`自动` / `简体中文` / `English`）、Meteocons 矢量图标。
- **动效** — 指标条平滑过渡、卡片错峰入场、图标交叉淡入，全部受系统「减少动态效果」开关门控。

## 安装

```bash
git clone https://github.com/TengJoe/simple-weather-rs
cd simple-weather-rs
bash tools/install.sh
```

`install.sh` 在检测到 `cargo` 时从源码构建，否则从 GitHub Releases 下载已校验的静态二进制：

```bash
bash tools/install.sh --from-source          # 强制 cargo 构建
bash tools/install.sh --from-release 0.1.0   # 下载并校验 SHA256SUMS
```

依赖：`glib-compile-schemas`（Debian/Ubuntu 为 `libglib2.0-dev-bin`，Fedora/Arch 为 `glib2`，
openSUSE 为 `glib2-tools`）。仅 `--from-source` 需要 `cargo`。

> **Wayland**：首次安装、或改动 `extension.js` / `lib/weatherHelpers.js` 后需**注销并重新登录**
> —— GNOME Shell 会缓存已加载的 ES 模块，禁用/启用只会重新加载 CSS。

### 卸载

```bash
bash tools/uninstall.sh
```

配置（`~/.config/simple-weather-rs`）与缓存（`~/.cache/simple-weather-rs`）会被保留。

## 配置

所有选项都可在设置窗口（面板右上角齿轮）完成，也可直接编辑
`~/.config/simple-weather-rs/config.json`：

```json
{
  "city": "你的城市",
  "latitude": 39.9042,
  "longitude": 116.4074,
  "timezone": "Asia/Shanghai",
  "provider": "open-meteo"
}
```

默认使用免密钥的 Open-Meteo，开箱即用；如需切换和风天气，请按下方小节配置。内置默认城市为北京（`39.9042, 116.4074`）。请在 **位置与数据源** 中设置你自己的位置，
或运行 `weatherctl auto-locate --apply`。

### 获取和风天气 API Key

1. 登录 [console.qweather.com](https://console.qweather.com/)。
2. **项目管理 → 创建项目**，订阅类型选 **免费订阅**。
3. **创建凭据 → API KEY**（不要选 JWT）。
4. 在 **设置** 页复制专属 **API Host**（形如 `xxxxxx.re.qweatherapi.com`，不带 `https://`）。
5. 把两者填入设置页；或用标准输入写入，避免密钥出现在进程参数中：

   ```bash
   weatherctl set-config --provider qweather \
     --qweather-host your-api-host.qweatherapi.com --qweather-key-stdin
   ```

## 命令行

```
weatherctl fetch [--force] [--locate] [--no-notify] [--lang zh|en] [--max-age-secs N] [--json]
weatherctl status [--json | --format text|json|waybar] [--lang zh|en]
weatherctl doctor [--json]
weatherctl search-city <查询> [--lang zh|en] [--json]
weatherctl auto-locate [--apply] [--fetch] [--lang zh|en] [--json]
weatherctl locations <list | save-current | add | remove | select> [...]
weatherctl check-alerts [--json] [--send] [--force-test] [--lang zh|en]
weatherctl get-config | check-config
weatherctl set-config [...]
weatherctl --version
```

`weatherctl doctor --json` 可查看当月和风配额实际用量。
`weatherctl` 后端同样支持 macOS 与 Windows 原生运行（自动使用系统配置/缓存目录与系统通知），`weatherctl status --format waybar` 可直接输出 Waybar 兼容 JSON（`text` / `alt` / `tooltip` / `class`），方便接入 Hyprland / Sway / Niri / SketchyBar 等桌面环境。

## 隐私

无遥测、无分析、无追踪。API Key 与坐标仅保存在本机
`~/.config/simple-weather-rs/config.json`（权限 `0600`），**永不上传**。
对外请求仅限：

| 服务 | 用途 | 许可 |
|---|---|---|
| [Open-Meteo](https://open-meteo.com/) | 天气 + 空气质量 | CC BY 4.0 |
| [和风天气 QWeather](https://www.qweather.com/) | 可选数据源 | — |
| [中央气象台 NMC](https://www.nmc.cn/) | 地面站校准（中国大陆） | — |
| [OpenStreetMap Nominatim](https://nominatim.org/) | 地理编码 | ODbL |
| `myip.ipip.net` / `ipwho.is` | 仅 `auto-locate` 时 IP 定位 | — |

## 致谢

- [SimpleWeather](https://github.com/romanlefler/SimpleWeather)（Roman Lefler，GPL-3.0-or-later）
  — 移植并改编了数据源与天气状况映射逻辑。
- [Meteocons](https://github.com/basmilius/weather-icons)（Bas Milius，MIT）— 内置 SVG 天气图标。

完整归属见 [NOTICE](NOTICE)。

## 开发

```bash
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
node tests/test_extension.mjs
node tests/test_standards.mjs
bash tools/verify.sh --quick   # 离线 Rust/JS 测试 + Schema/图标 + 打包一致性
bash tools/verify.sh --live    # 附加实时数据源与 systemd/GNOME 状态检查
```

详见 [CONTRIBUTING.md](CONTRIBUTING.md) 与 [CHANGELOG.md](CHANGELOG.md)。

## 许可证

GPL-3.0-or-later，见 [LICENSE](LICENSE)。
