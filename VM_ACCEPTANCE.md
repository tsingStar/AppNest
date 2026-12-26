# AppNest 隔离 VM 合成验收（0.1.3）

本流程只用于可丢弃 Windows 11 x64 虚拟机或专用隔离测试机。不要在日常宿主机运行下面的登记脚本、真实卸载或迁移测试。需要两个固定本地 NTFS 卷、标准用户、足够磁盘空间；先建立可回滚 VM 快照。

## 准备测试材料

复制 0.1.3 安装包、New-AppNestAcceptanceFixture.ps1、Register-AppNestAcceptanceFixture.ps1、AppNestFixtureInstaller.exe、AppNestFixtureUninstaller.exe 与本清单至隔离测试机。两个 Fixture EXE 只是模拟安装/卸载启动及创建文件的无害程序，不安装或卸载真实软件、不写注册表、不删除文件；只在具有精确合成标记的目录创建新文件。登记脚本仅能建立或移除该合成夹具的唯一 HKCU 卸载键，需明确传入 -DisposableVM，确认路径、marker 及夹具 EXE SHA256；只能在可丢弃 VM 中使用，不能依靠参数自动识别 VM。宿主端仅进行了脚本语法检查，没有执行登记或删除。

在隔离 VM 两个卷分别建立专用空父目录，例如 D:\AppNestTest 和 E:\AppNestTest（按实际卷调整），然后执行：

```powershell
.\New-AppNestAcceptanceFixture.ps1 -SourceParent D:\AppNestTest -DestinationParent E:\AppNestTest
```

记录脚本返回的实际 Source / DestinationVault。把两个 Fixture EXE 复制到实际 Source；在 PowerShell 将实际 Source 路径赋给 $source。仅在此隔离 VM：

```powershell
.\Register-AppNestAcceptanceFixture.ps1 -Action Register -Source $source -DisposableVM
```

确认对唯一 synthetic key 的创建，不覆盖任何原有登记。不要在宿主机运行。

## 应用级重置与卸载链路

1. 安装 AppNest x64 0.1.3，选择隔离测试卷。验证程序启动、无演示标识、登记读取及窗口分辨率。安装包未签名，签名提示不能视为信任认证。
2. 托管安装：原生选择 Source，观察基线；选择 AppNestFixtureInstaller.exe，确认启动并刷新父进程退出，手动完成观察，应创建 runtime-generated.txt。仅模拟文件生成，不表示实际安装或完整归因。刷新清单，打开脚本注册的 AppNest Acceptance 测试应用。
3. 用应用详情“管理关联目录”关联该 Source。若已创建其他应用重叠目录，确认共享根不允许建立应用内容基线。进入“重置”，选择 Source 和独立非系统盘 DestinationVault 创建内容基线；保存记录并重启 AppNest，核查基线历史可读、摘要校验可用。此时是经用户确认的文件状态，而不是自动识别出的出厂状态。
4. 仅在 Source 合成目录内改写 config.ini，删除明确合成的 nested/payload.bin，再新建独立合成 user-data.txt。选择应用内容基线并验证、生成原位置预览，确认匹配缺失/变更/额外，点击统一恢复并在原生对话框核对完整清单。核验缺失文件恢复、config.ini 回到初始内容、原件/审计保留、user-data.txt 内容不变。可在新一轮合成数据中注入文件锁、特殊属性、路径别名、基线被篡改、目录重建、共享等情况，保留错误及部分审计。
5. 在同一应用详情点击“卸载”，识别登记中的 AppNestFixtureUninstaller.exe（安装位置内独立普通 EXE、无参数），确认应用和文件指纹，实际启动合成卸载器并刷新退出，应创建 uninstall-complete.txt。此时原登记依然存在，检查原登记及关联残留应拒绝。再仅在隔离 VM 模拟该唯一合成登记完成：

```powershell
.\Register-AppNestAcceptanceFixture.ps1 -Action Complete -Source $source -DisposableVM
```

6. 刷新应用清单确认合成应用消失，从卸载历史或操作日志进入“查看应用残留”；先核查原登记缺失，再选择卸载前基线，原生确认只读预览。仅与基线相同的普通文件可勾选（无默认勾选）；选择 nested/payload.bin，不选夹具 EXE、marker 及未知数据。选择独立同卷回收库（在 Source 父目录内另建专用空目录），确认隔离。核验明确选中文件已不在 Source、其他文件及未知数据保留，payload 完整，关联 residual-context.json 审计并可用“快照与还原”验证和恢复 payload。
7. MSI 兼容验收需另一套明确无害的测试 MSI（单独测试 ProductCode，独立安装位置，无真实应用/重要数据；当前 kit 不含 MSI 包）。只在隔离 VM 安装测试 MSI，确保标准 WindowsInstaller=1 登记、产品名称/发布者/版本/上下文可核对；在 AppNest 识别并确认，核对 GUI 正常运行，只使用系统 msiexec 的固定产品卸载和 /norestart。如果返回 3010，不自动重启或进入关联清理；按隔离 VM 计划处理后重新检查真实状态。无法匹配的 MSI 或带参数 EXE 使用 Windows 已安装应用设置，不要绕过安全节点。

## 数据迁移与真实隔离验证

使用第二个独立合成 Source（重新运行第一脚本；无需复用旧应用基线），避免目录物理身份改变后错误使用原基线。

8. 托管迁移：选择 Source 和 DestinationVault，只读预览、准备副本、确认切换，检查原路径是 Junction，原路径读写内容位于目标卷、旧原件仍保留。修改原路径中的合成运行文件并确认目标变化。
9. 可选释放空间：仅在不同 NTFS 卷独立归档旧原件、核验并额外确认后执行。检查归档中初始文件、源卷可用空间、实时数据和旧根；有不符立即停止保留审计。
10. 迁回：原生选迁移审计和原链接物理父目录（Source 的父目录），检查当前运行数据、准备新同卷副本、确认迁回。原路径为物理目录、保留运行后数据及原留存副本。真实跨卷验证必须记录磁盘、文件权限和路径身份。
11. 故障注入仅使用合成文件：预览后更改文件、取消原生确认、制造关联目录重叠或链接、磁盘空间不足、文件锁定及异常关闭，确认拒绝/部分完成的原件和审计记录一致。验证同名物理目录重建、登记复用、共享应用与未知数据不被自动处理。
12. 卸载 AppNest 自身，确认对其他应用无影响。清理夹具优先回滚或丢弃专用 VM 快照，不对含链接路径或任意用户文件递归删除。

隔离 VM 真正业务执行前，本项目的原生核心合成测试、模拟 IPC、Windows 隐藏 WebView2 烟测或打包成功均不等于真实应用安装卸载、原生对话框以及真实跨卷完整验收。
