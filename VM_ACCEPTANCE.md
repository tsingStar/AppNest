# AppNest 隔离 VM 合成验收（0.1.6）

本流程只用于可丢弃 Windows 11 x64 虚拟机或专用隔离测试机。不要在日常宿主机运行下面的登记脚本、真实卸载或迁移测试。需要两个固定本地 NTFS 卷、标准用户、足够磁盘空间；先建立可回滚 VM 快照。

## 准备测试材料

复制 0.1.6 安装包、New-AppNestAcceptanceFixture.ps1、Register-AppNestAcceptanceFixture.ps1、AppNestFixtureInstaller.exe、AppNestFixtureUninstaller.exe、AppNestAcceptanceFixture.msi、Test-AppNestAcceptanceMsi.ps1 和本清单到可丢弃 VM。Fixture EXE 仅生成合成标记，登记脚本只操作专用合成键并要求 -DisposableVM、核对路径、marker 和夹具 EXE SHA256；该参数不代表能自动识别 VM。MSI 是真实 Windows Installer 测试包，仅安装唯一惰性文本及专用 HKCU 标记，无升级移除、服务、驱动或可执行载荷。宿主仅构建、静态核对，未运行安装/卸载。

在隔离 VM 两个卷分别建立专用空父目录，例如 D:\AppNestTest 和 E:\AppNestTest（按实际卷调整），然后执行：

```powershell
.\New-AppNestAcceptanceFixture.ps1 -SourceParent D:\AppNestTest -DestinationParent E:\AppNestTest
```

记录脚本返回的实际 Source / DestinationVault，复制两只 Fixture EXE 到实际 Source。把 Source 路径保存在 PowerShell 的 $source 变量中。此时不要先执行登记脚本；应在 AppNest 已采集安装前登记基线后才创建专用测试登记。

## 应用级重置与卸载链路

1. 安装 AppNest x64 0.1.6，选择隔离测试卷。验证程序启动、无演示标识、登记读取及窗口分辨率。安装包未签名，签名提示不能视为信任认证。
2. 托管安装：原生选择 Source，开始目录观察并采集安装前登记基线。选择并确认运行 AppNestFixtureInstaller.exe，刷新父进程退出。仅在可丢弃 VM 执行 `.\Register-AppNestAcceptanceFixture.ps1 -Action Register -Source $source -DisposableVM` 创建一次专用合成登记，确认未覆盖原有登记。采集后置登记，完成观察；历史点击“查找新增登记候选”应显示该测试应用；点击“关联原观察目录”，重新原生选择 Source 并确认。核对登记候选一致性与资源追踪绑定；重复关联、取消、候选变化或选错目录应拒绝。runtime-generated.txt 为合成新文件，不代表真正商业软件安装成功。
3. 在应用详情确认关联 Source 已存在，避免重复关联；亦可从已关联安装观察直接进入内容基线向导，核验只优先选中准确的关联目录，不自动开始备份；另测试共享根不得建立内容基线。如未执行第2步，可手工关联明确的应用资源目录。进入重置操作，选择 Source 和独立非系统卷 DestinationVault 建立真实内容基线，核对历史、摘要，重启 AppNest 后再次查看。观察基线不等同内容备份，初始状态由用户确认。
3a. 在应用资源清单点击“读取关联资源”，核对刚关联目录、仅当前精确登记及默认保护，未观察状态不可显示0占用；开始资源追踪后返回应用详情刷新只读历史摘要，核对时间和差异，不触发自动扫描。然后在资源追踪对明确关联的 Source 启动15分钟自动观察，原生确认后仅在合成目录新增一个独立测试文件；等待一轮采样，验证差异，切换页面再返回，手动结束。退出并重新打开 AppNest 时不应自动复活观察。可在独立的第二次合成会话异常退出并超过截止时间60秒后重新打开，确认结案只保留最后证据，不重新读取或删除文件。
3b. 运行依赖线索：仅在隔离 VM 中手工准备明确指向 Source 内夹具 EXE 的专用合成计划任务（禁用且无触发运行）；检查应用详情中的关联计划任务只展示匹配的任务名和执行路径、默认保护，不展示参数或改变任务状态。使用同前缀但不同目录的另一个专用合成任务作为反例，确认不匹配。应用不要求服务或任务必须存在，无法访问和未知线索不得认定为无关联或可删除。不要在日常宿主机创建/修改任务或服务，回滚 VM 即可清理。
4. 仅在 Source 合成目录内改写 config.ini，删除明确合成的 nested/payload.bin，再新建独立合成 user-data.txt。选择应用内容基线并验证、生成原位置预览，确认匹配缺失/变更/额外，点击统一恢复并在原生对话框核对完整清单。核验缺失文件恢复、config.ini 回到初始内容、原件/审计保留、user-data.txt 内容不变。可在新一轮合成数据中注入文件锁、特殊属性、路径别名、基线被篡改、目录重建、共享等情况，保留错误及部分审计。
5. 在同一应用详情点击“卸载”，识别登记中的 AppNestFixtureUninstaller.exe（安装位置内独立普通 EXE、无参数），确认应用和文件指纹，实际启动合成卸载器并刷新退出，应创建 uninstall-complete.txt。此时原登记依然存在，检查原登记及关联残留应拒绝。再仅在隔离 VM 模拟该唯一合成登记完成：

```powershell
.\Register-AppNestAcceptanceFixture.ps1 -Action Complete -Source $source -DisposableVM
```

6. 刷新应用清单确认合成应用消失，从卸载历史或操作日志进入“查看应用残留”；先核查原登记缺失，再选择卸载前基线，原生确认只读预览。仅与基线相同的普通文件可勾选（无默认勾选）；选择 nested/payload.bin，不选夹具 EXE、marker 及未知数据。选择独立同卷回收库（在 Source 父目录内另建专用空目录），确认隔离。核验明确选中文件已不在 Source、其他文件及未知数据保留，payload 完整，关联 residual-context.json 审计并可用“快照与还原”验证和恢复 payload。
7. 正规 MSI：仅在可丢弃 VM 中使用套件 AppNestAcceptanceFixture.msi。先运行 `.\Test-AppNestAcceptanceMsi.ps1 -MsiPath .\AppNestAcceptanceFixture.msi`；验证 ProductCode `{6434453E-1AFA-4673-ACAF-1AF674191A4E}`、per-user、x64、唯一惰性文本、仅 Type 51 安装位置属性且无升级移除。确认无同 GUID 产品后，双击测试 MSI 或在 VM 中运行 `msiexec.exe /i AppNestAcceptanceFixture.msi /norestart`，记录实际退出码。验证 `%LOCALAPPDATA%\AppNestAcceptanceMSI-6434453E\appnest-fixture.txt` 与专用产品登记、WindowsInstaller=1、InstallLocation 对应；刷新 AppNest，选中 AppNest Acceptance MSI Fixture 6434453E 的应用详情，点击卸载并确认实际 GUI 使用系统 msiexec 的固定产品 GUID 与 /norestart。退出后检查真实 MSI 登记及惰性文件均消失（仅空目录可移除），不是脚本模拟注销；3010 必须阻止后续残留清理，记录重启后复核。任何失败均记录，不绕过安全检查，不运行真实其他软件。

## 数据迁移与真实隔离验证

使用第二个独立合成 Source（重新运行第一脚本；无需复用旧应用基线），避免目录物理身份改变后错误使用原基线。

8. 托管迁移：选择 Source 和 DestinationVault，只读预览、准备副本、确认切换，检查原路径是 Junction，原路径读写内容位于目标卷、旧原件仍保留。修改原路径中的合成运行文件并确认目标变化。
9. 可选释放空间：仅在不同 NTFS 卷独立归档旧原件、核验并额外确认后执行。检查归档中初始文件、源卷可用空间、实时数据和旧根；有不符立即停止保留审计。
10. 迁回：原生选迁移审计和原链接物理父目录（Source 的父目录），检查当前运行数据、准备新同卷副本、确认迁回。原路径为物理目录、保留运行后数据及原留存副本。真实跨卷验证必须记录磁盘、文件权限和路径身份。
11. 故障注入仅使用合成文件：预览后更改文件、取消原生确认、制造关联目录重叠或链接、磁盘空间不足、文件锁定及异常关闭，确认拒绝/部分完成的原件和审计记录一致。验证同名物理目录重建、登记复用、共享应用与未知数据不被自动处理。
12. 卸载 AppNest 自身，确认对其他应用无影响。清理夹具优先回滚或丢弃专用 VM 快照，不对含链接路径或任意用户文件递归删除。

隔离 VM 真正业务执行前，本项目的原生核心合成测试、模拟 IPC、Windows 隐藏 WebView2 烟测或打包成功均不等于真实应用安装卸载、原生对话框以及真实跨卷完整验收。

## V1 候选验收门槛（不代表已完成真实业务验收）

记录 VM OS/版本、两个 NTFS 卷、安装包及夹具 SHA256、每一阶段实际退出码与实际文件/登记/审计状态。核心合成测试和模拟 IPC 已通过只能证明实现逻辑和工作流；以下全部真实验证后才可以把候选称为 V1 通过：

| 验收项 | 必须获得的实际证据 |
| --- | --- |
| 安装/关联/观察 | NSIS 实际安装可启动；受控合成 EXE、完整登记前后证据、精确关联、人工/自动观察及中断结案 |
| 内容备份及重置 | 实际新备份独立哈希、缺失/冲突复原、未知额外及原件保留；重启后可读取历史 |
| EXE/MSI 卸载 | 仅测试产品真实卸载或专用模拟登记完成、原登记消失、MSI 结果及重启保护 |
| 关联残留 | 仅明确选择且与基线一致的普通文件可恢复隔离；真实文件与审计一致 |
| 跨盘与回退 | 真实不同 NTFS 卷的复制、权限/内容核对、Junction 切换、实时数据保留、另卷归档后故障安全及迁回 |
| 保护机制 | 共享/未知、系统根、链接、过期预览、身份变化、锁文件、取消及可恢复故障拒绝；匹配服务/任务只读、不变更配置 |

任一项未取得证据时标记“待验证”而非通过；任何失败时不绕过保护，不执行真实用户软件操作。高级全系统写入归因、内核级隔离、全部注册表和复杂 NTFS 元数据的还原不属于本候选的安全承诺。
