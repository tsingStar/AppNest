# 路线图

本文件仅描述实现状态，不代表发布认证或测试认证。不含日期。

## 已实现
- 应用清单（inventory）。
- 元数据快照与桌面端 UI。
- 有界、仅元数据、只读的差异比较。
- 安装观察状态与审计（InstallSession 的 pending/completed/failed/cancelled 状态，以及 install_observations 的校验 JSON 记录）。

## 计划
- 安装器选择与启动 UI、注册表/进程归因（核心编排即 installation_flow 已实现）。
- 内容备份与恢复。
- 受保护卸载。
- Junction 迁移。
- 相关 UI。
- 打包。
- 隔离环境验收。
