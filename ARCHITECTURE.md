# 第一阶段架构

- Cargo workspace 的 appnest 是 Tauri 2 宿主。唯一业务命令 inventory 在线程池中查询，不接受路径、脚本或命令。没有 shell 插件、后台服务或写入 IPC。
- appnest-core 的 windows 适配器通过 winreg 以 KEY_READ 打开 HKLM 和 HKCU 的 SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall，显式选择两个 WOW64 视图。忽略 SystemComponent=1 和缺少显示名称的条目。根不存在视为空，访问拒绝和字符串读取异常记录为警告。枚举中断会跳到下一视图。缺失或格式不符的 EstimatedSize 显示未知。该估值按 KiB 换算，汇总可能包含重复或共享空间。
- inventory 按范围、子键、名称、发布者、版本及登记位置保守合并同一条目的不同视图，保留来源。键名不同可能重复，登记相同的不同架构可能合并。清单可能含更新程序，也可能缺少便携应用。登记路径不会被打开、解析链接或扫描。
- inventory 的 App::registration_id() 提供保守的稳定登记标识：仅接受 HKCU/HKLM、32/64 视图且键名非空的来源，以 splitn(3, '/') 解析并统一小写，保留视图与配置单元以免把彼此独立的登记混同；对已合并记录取全部有效规范来源的字典序最小值，因此与来源顺序以及名称、发布者、版本、登记位置无关，无有效来源时返回 None。来源消失或被复用于其他应用、以及 Wow64 视图歧义都会削弱其稳定性。该标识不表示归属或排他所有权，也不是永久应用身份。
- Vue 3 + TypeScript 的 model.ts 分开处理演示和桌面数据。桌面调用异常会展示错误。真实资源线索仅来自安装目录字段和卸载键，归属一律不确定。路径、依赖及资源占用不能从这些信息完整推断。
- 领域模型区分文件、配置、缓存、注册表、服务、任务与运行依赖。共享、用户数据、不确定三类默认保护。uninstaller 只筛选专属候选供复核。monitor 仅定义观察接口，migration 仅描述 Junction 方案与前置要求。托管安装、持续追踪、重置、卸载、迁移与迁回均未实现执行器。
- storage 由调用方提供 rusqlite 连接和应用 ID。inventory 表按应用保存 JSON 清单，snapshots 表以单条 INSERT SELECT 固化清单、应用 ID 和 Unix 秒数。snapshot 只统计候选、保护项与已知大小，不保存文件内容。Store::snapshot_history 目前仅在 core 内可用，桌面端既无落盘集成，也还没有真实备份。快照页只根据当前线索预览。未来需验证稳定应用 ID、权限、数据保留和版本迁移，再接入持久化。
- 任何变更操作都需另行授权并在隔离环境验证，包括冲突处理、重新核验归属、备份校验和失败回滚。
