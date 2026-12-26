# AppNest

Windows 11 x64 普通 Win32 应用的资源管理器。保留原有安装路径和启动方式。当前版本只读查询卸载登记信息，不提供强制沙箱，也无法保证发现每个程序或还原其状态。

## 开发与运行

在项目根目录执行。建议 Node.js 22.12+ 或 24、npm、稳定版 Rust。Windows 桌面开发还需要 x64 MSVC 工具链、Visual Studio C++ 桌面开发组件、Windows SDK 和 WebView2 Runtime。使用普通用户即可。

```sh
npm ci
npm run tauri dev
```

桌面命令自动启动 Vite，保持 1420 端口空闲。执行 `npm run tauri build -- --no-bundle` 构建本地程序，预期输出为 `target/release/appnest.exe`。本版本不生成安装器。窗口使用系统标题栏和原生最小化、最大化、关闭按钮。

在浏览器单独运行 `npm run dev`，访问 http://localhost:1420 。所有浏览器及非 Windows 预览都使用有明确标记的演示数据。Linux 和 macOS 仅支持前端演示及核心测试。

## 验证

```sh
cargo test --workspace --locked
npm run build
npx playwright install chromium
npm test
```

已有 Chromium 可设置 CHROMIUM_PATH 为浏览器可执行文件的绝对路径，跳过 Playwright 下载。界面测试启动独立 Vite 实例，用 Chromium 操作演示页、模拟部分查询失败及 IPC 失败。Rust 测试使用内存或临时 SQLite 数据库。详见 [架构](ARCHITECTURE.md) 和 [Windows 验收](WINDOWS.md)。
