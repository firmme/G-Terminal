# G-Terminal

原生 GPU 终端，把本地命令行、SSH 和串口连接放在同一个窗口。支持标签页和分屏，适合同时操作本机、服务器和开发板。不依赖 Electron 或 WebView。

## 安装

### Windows x64

首次安装 Scoop：从开始菜单打开普通 **PowerShell**（无需管理员），依次执行：

```powershell
Set-ExecutionPolicy -ExecutionPolicy RemoteSigned -Scope CurrentUser
irm https://get.scoop.sh | iex
scoop install git
```

已安装 Scoop 和 Git 可跳过；找不到 `scoop` 命令时，安装后关闭并重新打开终端。若电脑的组织策略限制脚本执行，请联系管理员。

安装 G-Terminal：

```powershell
scoop bucket add firmme https://github.com/firmme/scoop-bucket
scoop install firmme/g-terminal
```

也可以到 [GitHub Releases](https://github.com/firmme/G-Terminal/releases/latest) 下载 Windows 便携 ZIP，解压后运行 `g-terminal.exe`。推荐 Windows 11；本地终端使用 Windows 10 1809 起提供的 ConPTY。WinGet [首次收录已合并](https://github.com/microsoft/winget-pkgs/pull/502166)，等待安装源同步。

### macOS（Apple 芯片）

已安装 [Homebrew](https://brew.sh/) 时，在终端运行：

```sh
brew install --cask firmme/tap/g-terminal
```

也可以从 [GitHub Releases](https://github.com/firmme/G-Terminal/releases/latest) 下载 macOS arm64 包，解压后将 `G-Terminal.app` 拖到「应用程序」。macOS 包为自签名，未经过 Apple 公证。**只在确认是官方发布包、并核对 SHA‑256 后**，若首次打开仅因无法验证开发者而被拦截，可前往「系统设置 → 隐私与安全性 → 仍要打开」。如果系统提示恶意软件或文件已损坏，不要继续打开。参见 [Apple 的打开说明](https://support.apple.com/zh-cn/102445)和 [macOS 签名说明](docs/macos-signing.md)。

## 日常使用

1. **打开会话**：点左上角 **G** 菜单，选择本地终端、SSH 或串口。Windows 可选 PowerShell、CMD、WSL；串口可选择或手填端口，也可用 `auto`。
2. **管理连接**：将常用 SSH 或串口连接保存到侧栏，按项目分组并设置标签色。右键标签可复制会话或分屏。SSH 支持本机 Agent、密码、私钥、单级跳板机和本地端口转发；服务器指纹变化时会拒绝连接。
3. **传输文件**：在 SSH 会话中打开「文件与传输」，本地和远程目录并排查看。路径栏下拉可切换常用目录；Ctrl（macOS 为 Command）多选、Shift 连选、Ctrl/Command+A 全选，支持批量上传/下载、递归目录、传输队列、拖放上传和断点续传；终端也支持 ZMODEM 收发。
4. **跨设备同步**：在「偏好设置 → 连接列表同步 · OneDrive」登录个人 Microsoft 账号，即可同步连接与分组。不上传密码或私钥文件；服务器地址和用户名会写入云端配置，未做额外的客户端加密。详见 [OneDrive 接入与同步范围](docs/onedrive-sync.md)。

**用 SSH Agent 保管密钥**：在「偏好设置 → SSH 密钥」查看或管理本机 Agent，在连接里选择 Agent 认证。该模式只通过 Agent 签名：找不到 Agent 或指定密钥时会提示，不会回退读取私钥文件或使用密码。首次迁移时，请先保留离线加密备份，并验证 Agent 登录后再移走原文件。Windows 使用当前占用系统 Agent 入口的实现（OpenSSH 或 1Password，无法同时启用）；macOS 可在本机选择默认 Agent 或 1Password。1Password 的私钥请在 1Password 内管理。

常用快捷键：`Ctrl+Shift+T` 新建标签，`Ctrl+Shift+D` / `Ctrl+Shift+E` 左右／上下分屏，`Ctrl+Shift+F` 查找终端历史。macOS 上这三组快捷键用 `Cmd` 替代 `Ctrl`；`Ctrl+C` 仍用于中断 Shell。

## 界面截图

截图来自独立演示模式；连接、路径和终端输出均为示例。

![G-Terminal 主界面：本地 PowerShell 和分组连接侧栏](docs/screenshots/main.png)

![G 菜单：新建终端、SSH、串口、分屏和文件传输](docs/screenshots/menu.png)

<details>
<summary>串口连接和后台标签活动</summary>

![串口连接配置](docs/screenshots/serial-connection.png)

![后台标签收到新输出时显示下划线](docs/screenshots/tab-activity.png)

</details>

## 更多文档

- [OneDrive 配置、同步边界与凭据保护](docs/onedrive-sync.md)
- [macOS 签名、备份与旧凭据迁移](docs/macos-signing.md)
- [Windows 构建](scripts/build.ps1) · [Windows 打包](scripts/package.ps1) · [macOS 打包](scripts/package-macos.sh) · [演示截图生成](scripts/update-readme-screenshots.ps1)
- [MIT 许可证](LICENSE) · [所有发布版本](https://github.com/firmme/G-Terminal/releases)

Linux 保留构建入口，尚未做实机验收。终端兼容常用 VT / xterm 序列，但不支持 Kitty / Sixel 图像协议。
