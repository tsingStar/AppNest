# 第一阶段架构

- Cargo workspace 的 appnest 是 Tauri 2 宿主。业务命令为 inventory 以及 registration_snapshot_capture、registration_snapshot_history，均不接受调用方提供的路径、脚本或命令。没有 shell 插件、后台服务或修改系统的 IPC；快照 IPC 仅写 AppNest 自有元数据数据库。演示模式仍可浏览，但不可创建快照。桌面端以显式捕获与历史操作暴露这些能力。
- appnest-core 的 windows 适配器通过 winreg 以 KEY_READ 打开 HKLM 和 HKCU 的 SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall，显式选择两个 WOW64 视图。忽略 SystemComponent=1 和缺少显示名称的条目。根不存在视为空，访问拒绝和字符串读取异常记录为警告。枚举中断会跳到下一视图。缺失或格式不符的 EstimatedSize 显示未知。该估值按 KiB 换算，汇总可能包含重复或共享空间。
- inventory 按范围、子键、名称、发布者、版本及登记位置保守合并同一条目的不同视图，保留来源。键名不同可能重复，登记相同的不同架构可能合并。清单可能含更新程序，也可能缺少便携应用。登记路径不会被打开、解析链接或扫描。
- inventory 的 App::registration_id() 提供保守的稳定登记标识：仅接受 HKCU/HKLM、32/64 视图且键名非空的来源，以 splitn(3, '/') 解析并统一小写，保留视图与配置单元以免把彼此独立的登记混同；对已合并记录取全部有效规范来源的字典序最小值，因此与来源顺序以及名称、发布者、版本、登记位置无关，无有效来源时返回 None。来源消失或被复用于其他应用、以及 Wow64 视图歧义都会削弱其稳定性。该标识不表示归属或排他所有权，也不是永久应用身份。
- Vue 3 + TypeScript 的 model.ts 分开处理演示和桌面数据。桌面调用异常会展示错误。真实资源线索仅来自安装目录字段和卸载键，归属一律不确定。路径、依赖及资源占用不能从这些信息完整推断。
- 领域模型区分文件、配置、缓存、注册表、服务、任务与运行依赖。共享、用户数据、不确定三类默认保护。uninstaller 只筛选专属候选供复核。monitor 仅定义观察接口，migration 仅描述 Junction 方案与前置要求。托管安装、持续追踪、重置、卸载、迁移与迁回均未实现执行器。
- storage 由调用方提供 rusqlite 连接和应用 ID。持久化位于 AppNest 应用本地数据目录下的 appnest.sqlite：inventory 原子写入，history 保持不可变。捕获会重新扫描注册表，以唯一规范登记标识关联记录，仅保存未知元数据线索，不保存文件内容。历史读取不会创建不存在的数据库。文件备份与恢复、真实追踪、删除和迁移尚未实现，登记标识也可能被复用或改变。上述行为不代表已通过实际 UI 或 Windows 运行时测试。
- 任何变更操作都需另行授权并在隔离环境验证，包括冲突处理、重新核验归属、备份校验和失败回滚。
