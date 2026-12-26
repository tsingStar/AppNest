# 第一阶段架构

- Cargo workspace 的 appnest 是 Tauri 2 宿主。业务命令为 inventory 以及 registration_snapshot_capture、registration_snapshot_history，均不接受调用方提供的路径、脚本或命令。没有 shell 插件、后台服务或修改系统的 IPC；快照 IPC 仅写 AppNest 自有元数据数据库。演示模式仍可浏览，但不可创建快照。桌面端以显式捕获与历史操作暴露这些能力。
- appnest-core 的 windows 适配器通过 winreg 以 KEY_READ 打开 HKLM 和 HKCU 的 SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall，显式选择两个 WOW64 视图。忽略 SystemComponent=1 和缺少显示名称的条目。根不存在视为空，访问拒绝和字符串读取异常记录为警告。枚举中断会跳到下一视图。缺失或格式不符的 EstimatedSize 显示未知。该估值按 KiB 换算，汇总可能包含重复或共享空间。
- inventory 按范围、子键、名称、发布者、版本及登记位置保守合并同一条目的不同视图，保留来源。键名不同可能重复，登记相同的不同架构可能合并。清单可能含更新程序，也可能缺少便携应用。登记路径不会被打开、解析链接或扫描。
- inventory 的 App::registration_id() 提供保守的稳定登记标识：仅接受 HKCU/HKLM、32/64 视图且键名非空的来源，以 splitn(3, '/') 解析并统一小写，保留视图与配置单元以免把彼此独立的登记混同；对已合并记录取全部有效规范来源的字典序最小值，因此与来源顺序以及名称、发布者、版本、登记位置无关，无有效来源时返回 None。来源消失或被复用于其他应用、以及 Wow64 视图歧义都会削弱其稳定性。该标识不表示归属或排他所有权，也不是永久应用身份。
- Vue 3 + TypeScript 的 model.ts 分开处理演示和桌面数据。桌面调用异常会展示错误。真实资源线索仅来自安装目录字段和卸载键，归属一律不确定。路径、依赖及资源占用不能从这些信息完整推断。
- 领域模型区分文件、配置、缓存、注册表、服务、任务与运行依赖。共享、用户数据、不确定三类默认保护。uninstaller 只筛选专属候选供复核。monitor 现支持在显式提供的本地目录根上进行有界、仅元数据、只读的扫描：拒绝零容量、驱动器根、父级遍历、符号链接/重解析点，以及 Windows 上的 UNC/设备前缀；任一条目出错或超过条目上限都会使整个观察失败。其比较限定于相同的根与经校验的相对键，以确定的方式报告创建、元数据变更与缺失，但不比较内容，也不证明归属；竞态仍可能发生。安装器执行、文件/注册表监控集成、备份/恢复、真实清理与迁移均未实现。migration 仅描述 Junction 方案与前置要求。托管安装、持续追踪、重置、卸载、迁移与迁回均未实现执行器。
- storage 由调用方提供 rusqlite 连接和应用 ID。持久化位于 AppNest 应用本地数据目录下的 appnest.sqlite：inventory 原子写入，history 保持不可变。捕获会重新扫描注册表，以唯一规范登记标识关联记录，仅保存未知元数据线索，不保存文件内容。历史读取不会创建不存在的数据库。文件备份与恢复、真实追踪、删除和迁移尚未实现，登记标识也可能被复用或改变。上述行为不代表已通过实际 UI 或 Windows 运行时测试。
- storage 的 InstallSession 仅记录纯观察：状态为 pending、completed、failed、cancelled，并可选绑定规范登记标识；install_observations 表保存经校验的 JSON 格式的 baseline、after、diff 与 reason。重复或终态迁移会被原子地拒绝。该机制不执行进程、不写入操作系统、不证明归属，也不提供防篡改保证。它现由可见的手动观察面板驱动：路径选择与确认均使用 Tauri Rust 原生文件夹选择器及原生 OK/取消对话框（https://v2.tauri.app/plugin/dialog/），前端不能提供路径或 ID；每个桌面进程同一时间仅有一个活动范围，支持开始、完成与取消，并显示有界的历史摘要及扫描失败状态；应用重启后已存在的 pending 历史不会被自动恢复。
- installation_flow 现在验证可信调用方显式提供的根：容量限制在 1..100000，Windows 上在读取元数据前通过 GetDriveTypeW（https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-getdrivetypew）修正驱动器类型守卫，并重新校验规范根；begin 会持久化 baseline，finish 重新校验范围相等性、ID、时间与状态，扫描失败会创建 failed 会话且不留下部分变更，重复调用或根不符时不扫描，也不启动进程；手动观察 UI 经 Rust 原生命令编排，前端仅显示路径和会话 ID，不把它们作为操作参数传入。该流程不声明归属或因果关系，映射驱动器与类型守卫既不能证明身份，也不能防止竞态。目前尚无安装器启动、内容备份或归属证明。
- 任何变更操作都需另行授权并在隔离环境验证，包括冲突处理、重新核验归属、备份校验和失败回滚。
