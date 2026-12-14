## SimpleWeather RS v0.1.0 — 简约天气

首个公开版本。零驻留 Rust 天气后端（`weatherctl`）+ GNOME Shell 46–51 顶栏弹出面板。

### 亮点

- **零驻留架构** — systemd 用户级 `oneshot` 定时器周期拉取后进程立即退出，内存中无常驻进程。读缓存峰值 RSS 约 2.9 MiB。
- **数据源** — Open-Meteo（默认，免 Key）、和风天气 QWeather（可选，需自备 Key）。中国大陆自动用中央气象台（NMC）地面观测站校准当前实况，修正数值模型在冷空气过境时约 +2.4°C 的高估。
- **防计费硬熔断** — 和风天气按自然月本地计数，达到上限（默认 40,000 次）后物理拦截请求并自动降级到免费的 Open-Meteo · NMC。
- **预警** — 官方气象预警横幅 + 五类自动判定（危险天气码 / 降水概率 / 阵风 / AQI / 骤降）。点击桌面通知直接下拉打开面板。
- **界面** — 2×2 十字对齐网格、指标条形、中英文双语、动态效果（受系统"减少动态效果"开关门控）。

### 资产

| 文件 | 说明 |
|---|---|
| `weatherctl-0.1.0-x86_64-unknown-linux-musl.tar.gz` | Linux x86_64 静态二进制 |
| `weatherctl-0.1.0-aarch64-unknown-linux-musl.tar.gz` | Linux aarch64 静态二进制 |
| `weatherctl-0.1.0-aarch64-apple-darwin.tar.gz` | macOS Apple Silicon 原生二进制 |
| `weatherctl-0.1.0-x86_64-pc-windows-msvc.zip` | Windows x86_64 原生二进制 |
| `simple-weather-rs@tengjoe.github.io.shell-extension.zip` | GNOME 扩展包 |
| `SHA256SUMS.txt` | 校验和 |

### 安装

```bash
# 1. 解压并安装后端
tar xzf weatherctl-0.1.0-x86_64-unknown-linux-musl.tar.gz
install -Dm755 weatherctl-0.1.0-x86_64-unknown-linux-musl/weatherctl \
  ~/.local/libexec/simple-weather-rs/weatherctl
mkdir -p ~/.local/bin && ln -sf ~/.local/libexec/simple-weather-rs/weatherctl ~/.local/bin/weatherctl

# 2. 安装扩展
gnome-extensions install --force simple-weather-rs@tengjoe.github.io.shell-extension.zip
gnome-extensions enable simple-weather-rs@tengjoe.github.io
```

或从源码构建：`bash tools/install.sh`

> Wayland 用户安装后需**注销并重新登录**才会加载扩展。
> 校验：`sha256sum -c SHA256SUMS.txt`

### 完整变更

见 [CHANGELOG.md](https://github.com/TengJoe/simple-weather-rs/blob/main/CHANGELOG.md)。
