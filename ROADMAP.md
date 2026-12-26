# 路线图

本文件仅描述实现状态，不代表发布认证或测试认证。不含日期。

## 已实现
- 应用清单（inventory）。
- 元数据快照与桌面端 UI。
- 有界、仅元数据、只读的差异比较。
- 安装观察状态与审计（InstallSession 的 pending/completed/failed/cancelled 状态，以及 install_observations 的校验 JSON 记录）。
- 手动观察 UI：原生文件夹选择器与原生确认/取消对话框（https://v2.tauri.app/plugin/dialog/），前端不提供路径或 ID，单一活动范围，支持开始/完成/取消，并显示有界历史摘要与扫描失败状态。

## 计划
- 自动安装器启动与注册表/进程归因（核心编排 installation_flow 与手动观察 UI 已实现；安装器启动仍未实现）。
- 内容备份与恢复。
- 受保护卸载。
- Junction 迁移。
- 相关 UI。
- 打包。
- 隔离环境验收。
