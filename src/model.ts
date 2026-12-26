import { invoke, isTauri } from "@tauri-apps/api/core";
export type Owner = "专属资源" | "共享资源" | "用户数据" | "不确定";
export type Item = {
  name: string;
  original: string;
  actual?: string;
  owner: Owner;
  kib?: number;
};
export type App = {
  name: string;
  publisher: string;
  version: string;
  location: string;
  kib: number | null;
  sources: string[];
  items?: Item[];
  registration_id?: string | null;
};
export type Report = { apps: App[]; warnings: string[] };
export type SnapshotRow = [number, number];
export const uiSelfCheck = (globalThis as typeof globalThis & {__APPNEST_UI_SELF_CHECK__?:boolean}).__APPNEST_UI_SELF_CHECK__ === true;
export const demo = uiSelfCheck || !isTauri();
export async function load(): Promise<Report> {
  if (!demo) return invoke<Report>("inventory");
  const apps: App[] = [
    "Visual Studio Code",
    "IntelliJ IDEA",
    "Google Chrome",
    "Git",
    "Notepad++",
    "7-Zip",
  ].map((name, i) => {
    const location = "C:\\Apps\\" + name;
    const kib = [3355443, 5400000, 2730000, 400000, 56000, 13000][i];
    const moved = i === 0;
    return {
      name,
      publisher: [
        "Microsoft",
        "JetBrains",
        "Google",
        "Git for Windows",
        "Notepad++ Team",
        "Igor Pavlov",
      ][i],
      version: ["1.96.0", "2024.3", "131.0", "2.47", "8.7", "24.09"][i],
      location,
      kib,
      sources: ["HKLM/64/" + name],
      items: [
        {
          name: "程序文件",
          original: location,
          actual: moved ? "D:\\AppNest\\Code" : location,
          owner: "专属资源",
          kib: Math.floor(kib * 0.6),
        },
        {
          name: "缓存",
          original: "%LOCALAPPDATA%\\" + name + "\\Cache",
          owner: "专属资源",
          kib: Math.floor(kib * 0.2),
        },
        {
          name: "配置与工作区",
          original: "%APPDATA%\\" + name,
          owner: "用户数据",
          kib: Math.floor(kib * 0.2),
        },
        {
          name: "运行依赖",
          original: "Microsoft Visual C++ Runtime",
          owner: "共享资源",
        },
        {
          name: "注册表",
          original: "HKCU\\Software\\" + name,
          owner: "不确定",
        },
      ],
    };
  });
  return { apps, warnings: [] };
}
export function resources(a: App): Item[] {
  return (
    a.items ?? [
      ...(a.location
        ? [
            {
              name: "登记安装目录",
              original: a.location,
              owner: "不确定" as Owner,
            },
          ]
        : []),
      ...a.sources.map((source) => {
        const [scope, bits, ...key] = source.split("/");
        return {
          name: "卸载项 · " + bits + " 位视图",
          original:
            scope +
            "\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\" +
            key.join("/"),
          owner: "不确定" as Owner,
        };
      }),
    ]
  );
}
export async function captureSnapshot(a: App): Promise<number> {
  if (demo)
    throw new Error("演示模式无法采集快照，请使用桌面应用。");
  if (!a.registration_id)
    throw new Error("该应用缺少注册标识（registration_id），无法采集快照。");
  return invoke<number>("registration_snapshot_capture", {
    registrationId: a.registration_id,
  });
}
export async function snapshotHistory(a: App): Promise<SnapshotRow[]> {
  if (demo || !a.registration_id) return [];
  return invoke<SnapshotRow[]>("registration_snapshot_history", {
    registrationId: a.registration_id,
  });
}
export type InstallObservationSummary = {
  operation_id: string;
  registration_id: string | null;
  root_display: string;
  status: "pending" | "completed" | "failed" | "cancelled";
  started_unix: number;
  finished_unix: number | null;
  created: number;
  metadata_changed: number;
  missing: number;
  reason: string | null;
};
export async function chooseObservationRoot(): Promise<string | null> {
  if (demo)
    throw new Error("演示模式无法选择监控目录，请使用桌面应用。");
  return invoke<string | null>("observation_choose_root");
}
export async function beginObservation(): Promise<InstallObservationSummary> {
  if (demo) throw new Error("演示模式无法开始安装监控，请使用桌面应用。");
  return invoke<InstallObservationSummary>("observation_begin");
}
export async function finishObservation(): Promise<InstallObservationSummary> {
  if (demo) throw new Error("演示模式无法结束安装监控，请使用桌面应用。");
  return invoke<InstallObservationSummary>("observation_finish");
}
export async function cancelObservation(): Promise<InstallObservationSummary> {
  if (demo) throw new Error("演示模式无法取消安装监控，请使用桌面应用。");
  return invoke<InstallObservationSummary>("observation_cancel");
}
export async function activeObservation(): Promise<InstallObservationSummary | null> {
  if (demo) return null;
  return invoke<InstallObservationSummary | null>("observation_active");
}
export async function observationHistory(): Promise<InstallObservationSummary[]> {
  if (demo) return [];
  return invoke<InstallObservationSummary[]>("observation_history");
}
export type InstallerCandidate = [string, number, string, (string|null)?];
export type InstallerLaunchAudit = {
  operation_id: string;
  installer_display: string;
  bytes: number;
  sha256: string;
  requested_unix: number;
  registered_app?: {registration_id:string;app_name:string;version:string;publisher?:string|null;location?:string|null;msi_product_code?:string|null;sources:string[]};
  outcome:
    | "Prepared"
    | { Running: { pid: number; started_unix: number } }
    | {
        Exited: {
          pid: number;
          started_unix: number;
          finished_unix: number;
          exit_code: number | null;
          succeeded: boolean;
        };
      }
    | { LaunchFailed: { finished_unix: number; reason: string } };
};
export async function chooseInstaller(): Promise<InstallerCandidate | null> {
  if (demo) throw new Error("演示模式无法选择安装包，请使用桌面应用。");
  return invoke<InstallerCandidate | null>("installer_choose");
}
export async function launchSelectedInstaller(): Promise<InstallerLaunchAudit> {
  if (demo) throw new Error("演示模式无法启动安装包，请使用桌面应用。");
  return invoke<InstallerLaunchAudit>("installer_launch_selected");
}
export async function installerPoll(): Promise<InstallerLaunchAudit | null> {
  if (demo) return null;
  return invoke<InstallerLaunchAudit | null>("installer_poll");
}
export type RegistrationObservationSummary = [number, number, [number,number,number,number,number] | null];
export async function registrationObservationStatus(): Promise<RegistrationObservationSummary | null> {
  if (demo) return null;
  return invoke<RegistrationObservationSummary | null>("registration_observation_status");
}
export async function captureRegistrationBaseline(): Promise<RegistrationObservationSummary> {
  if (demo) throw new Error("演示模式不可扫描登记");
  return invoke<RegistrationObservationSummary>("registration_observation_baseline");
}
export async function captureRegistrationAfter(): Promise<RegistrationObservationSummary> {
  if (demo) throw new Error("演示模式不可扫描登记");
  return invoke<RegistrationObservationSummary>("registration_observation_after");
}
export type ContentBackupSummary = [string,string,number,number];
async function backupCommand<T>(command:string):Promise<T>{
  if(demo)throw new Error("演示模式不可操作真实文件");
  return invoke<T>(command);
}
export const chooseBackupSource=()=>backupCommand<string|null>("backup_choose_source");
export const chooseBackupVault=()=>backupCommand<string|null>("backup_choose_vault");
export const chooseBackupCapture=()=>backupCommand<string|null>("backup_choose_capture");
export const chooseRestoreDestination=()=>backupCommand<string|null>("backup_choose_restore_destination");
export const createContentBackup=()=>backupCommand<ContentBackupSummary>("backup_create");
export const verifyContentBackup=()=>backupCommand<ContentBackupSummary>("backup_verify");
export const restoreContentBackup=()=>backupCommand<string>("backup_restore");
export type OriginalRestorePreview=[string,number,number,number,number,[string,"MissingCandidate"|"Conflict"|"ExtraProtected"][],number?,string[]?];
export const chooseOriginalTarget=()=>backupCommand<string|null>("backup_choose_original_target");
export const previewOriginalRestore=()=>backupCommand<OriginalRestorePreview>("backup_preview_original");
export const restoreMissing=()=>backupCommand<[number,string]>("backup_restore_missing");
export const prepareConflictRestore=()=>backupCommand<[number,string]>("backup_prepare_conflicts");
export const commitConflictRestore=()=>backupCommand<[number,string]>("backup_commit_conflicts");
export function size(k?: number | null) {
  if (k == null) return "未知";
  if (k < 1024) return k + " KB";
  return k >= 1048576
    ? (k / 1048576).toFixed(2) + " GB"
    : (k / 1024).toFixed(1) + " MB";
}

export type QuarantinePreview=[number,number,[string,number][]];
export const chooseQuarantineSource=()=>backupCommand<string|null>("quarantine_choose_source");
export const chooseQuarantineVault=()=>backupCommand<string|null>("quarantine_choose_vault");
export const chooseQuarantineFiles=()=>backupCommand<QuarantinePreview|null>("quarantine_choose_files");
export const applyQuarantine=()=>backupCommand<[number,string]>("quarantine_apply");
export type UninstallerStatus=[InstallerLaunchAudit,boolean];
export async function chooseRegisteredUninstaller(registrationId:string):Promise<InstallerCandidate>{
  if(demo)throw new Error("演示模式不能识别卸载器");
  return invoke<InstallerCandidate>("uninstaller_choose_registered",{registrationId});
}
export async function checkUninstallerRegistration(registrationId:string,operationId:string):Promise<boolean>{
  if(demo)throw new Error("演示模式不能检查登记");
  return invoke<boolean>("uninstaller_check_registration",{registrationId,operationId});
}
export const openWindowsAppsSettings=()=>backupCommand<void>("uninstaller_open_windows_settings");
export const chooseUninstaller=()=>backupCommand<InstallerCandidate|null>("uninstaller_choose");
export const launchUninstaller=()=>backupCommand<UninstallerStatus>("uninstaller_launch_selected");
export const pollUninstaller=()=>backupCommand<UninstallerStatus|null>("uninstaller_poll");
export type MigrationPreview=[string,string,number,number,number,string[]];
export type MigrationPrepared=[string,string,string,string,number];
export type MigrationCommitted=[string,string,string,string];
export const chooseMigrationSource=()=>backupCommand<string|null>("migration_choose_source");
export const chooseMigrationDestination=()=>backupCommand<string|null>("migration_choose_destination");
export const previewMigration=()=>backupCommand<MigrationPreview>("migration_preview");
export const prepareMigration=()=>backupCommand<MigrationPrepared>("migration_prepare");
export const commitMigration=()=>backupCommand<MigrationCommitted>("migration_commit");
export const chooseMigrationReturnAudit=()=>backupCommand<string|null>("migration_choose_return_audit");
export const chooseMigrationReturnParent=()=>backupCommand<string|null>("migration_choose_return_parent");
export const previewMigrationReturn=()=>backupCommand<MigrationPreview>("migration_return_preview");
export const prepareMigrationReturn=()=>backupCommand<MigrationPrepared>("migration_return_prepare");
export const commitMigrationReturn=()=>backupCommand<[string,string]>("migration_return_commit");
export type BoundRoot={id:string;registration_id:string;app_name:string;root_display:string;approved_unix:number;shared:boolean};
export type ManagedChangeCounts={created:number;changed:number;missing:number};
export type ManagedObservation={root:BoundRoot;scans:number;last_unix:number|null;actual_root?:string|null;files:number;bytes:number;baseline:ManagedChangeCounts;previous:ManagedChangeCounts;examples:[string,"Created"|"MetadataChanged"|"Missing"][]};
export async function managedList():Promise<ManagedObservation[]>{return demo?[]:invoke<ManagedObservation[]>("managed_list");}
export async function managedAppResources(registrationId:string):Promise<ManagedObservation[]>{return demo?[]:invoke<ManagedObservation[]>("managed_app_resources",{registrationId});}
export async function attachManagedRoot(registrationId:string):Promise<BoundRoot|null>{if(demo)throw new Error("演示模式不能关联目录");return invoke<BoundRoot|null>("managed_attach",{registrationId});}
export async function scanManagedRoot(rootId:string):Promise<ManagedObservation>{if(demo)throw new Error("演示模式不能观察文件");return invoke<ManagedObservation>("managed_scan",{rootId});}
export type ReleasePrepared=[string,string,string,number,number];
export type ReleaseReceipt=[number,number,string,string];
export const previewOldRelease=()=>backupCommand<MigrationPreview>("migration_release_preview");
export const prepareOldRelease=()=>backupCommand<ReleasePrepared>("migration_release_prepare");
export const commitOldRelease=()=>backupCommand<ReleaseReceipt>("migration_release_commit");
export type RootSuggestion={path_display:string;reason:string};
export async function suggestManagedRoots(registrationId:string):Promise<RootSuggestion[]>{if(demo)return [];return invoke<RootSuggestion[]>("managed_suggest",{registrationId});}
export async function attachManagedSuggestion(registrationId:string,index:number):Promise<BoundRoot|null>{if(demo)throw new Error("演示模式不能关联目录");return invoke<BoundRoot|null>("managed_attach_suggestion",{registrationId,index});}
export async function scanManagedMigratedRoot(rootId:string):Promise<ManagedObservation>{if(demo)throw new Error("演示模式不能观察文件");return invoke<ManagedObservation>("managed_scan_migrated",{rootId});}
export type AuditOverview=[InstallObservationSummary[],InstallerLaunchAudit[],InstallerLaunchAudit[]];
export type AuditFolderHint={root_display:string;receipts:{name:string;bytes:number|null;protected:boolean}[]};
export type AppPreferences=[string,string,string,boolean];
export async function readAuditOverview():Promise<AuditOverview>{return demo?[[],[],[]]:invoke<AuditOverview>("audit_overview");}
export const inspectAuditFolder=()=>backupCommand<AuditFolderHint|null>("audit_inspect_folder");
export async function readAppPreferences():Promise<AppPreferences>{if(demo)throw new Error("演示模式不查询实际路径");return invoke<AppPreferences>("app_preferences");}

export type AppContentBaseline={
  capture_id:string;root_id:string;registration_id:string;app_name:string;
  publisher:string;version:string;location:string;root_display:string;vault_display:string;
  captured_unix:number;manifest_sha256:string;files:number;bytes:number;
};
export type AppBaselineSelection=[ContentBackupSummary,string];
export async function appBaselineHistory(registrationId:string):Promise<AppContentBaseline[]>{
  return demo?[]:invoke<AppContentBaseline[]>("app_baseline_history",{registrationId});
}
export async function captureAppBaseline(registrationId:string,rootId:string):Promise<AppContentBaseline|null>{
  if(demo)throw new Error("演示模式不能备份应用内容");
  return invoke<AppContentBaseline|null>("app_baseline_capture",{registrationId,rootId});
}
export async function selectAppBaseline(registrationId:string,captureId:string):Promise<AppBaselineSelection|null>{
  if(demo)throw new Error("演示模式不能选择应用内容基线");
  return invoke<AppBaselineSelection|null>("app_baseline_select",{registrationId,captureId});
}


export type BoundResetOutcome={status:"verified"|"incomplete";restored_missing:number;replaced_conflicts:number;protected_extra:number;missing_audit:string|null;conflict_audit:string|null;error:string|null};
export const applyBoundReset=()=>backupCommand<BoundResetOutcome>("backup_reset_bound");


export type ResidualPreview={operation_id:string;capture_id:string;root_display:string;matching_total:number;missing:number;protected_changes:number;not_previewed:number;candidates:[string,number][]};
export async function residualBaselines(operationId:string):Promise<AppContentBaseline[]>{
  if(demo)throw new Error("演示模式不能检查卸载历史");
  return invoke<AppContentBaseline[]>("uninstaller_residual_baselines",{operationId});
}
export async function residualPreview(operationId:string,captureId:string):Promise<ResidualPreview|null>{
  if(demo)throw new Error("演示模式不能预览残留");
  return invoke<ResidualPreview|null>("uninstaller_residual_preview",{operationId,captureId});
}
export async function residualApply(indices:number[]):Promise<[number,string]|null>{
  if(demo)throw new Error("演示模式不能隔离残留文件");
  return invoke<[number,string]|null>("uninstaller_residual_apply",{indices});
}


export type ApplicationProcessProbe={supported:boolean;root_display:string;matches:{pid:number;parent_pid:number;image:string}[];matched_total:number;scanned:number;unavailable:number;truncated:boolean;reason:string|null};
export async function probeAppRuntime(registrationId:string):Promise<ApplicationProcessProbe>{
  if(demo)throw new Error("演示模式不读取运行进程");
  return invoke<ApplicationProcessProbe>("app_runtime_probe",{registrationId});
}


export type RuntimeWatchSummary={session_id:string;registration_id:string;root_id:string;app_name:string;root_display:string;started_unix:number;deadline_unix:number;last_unix:number;finished_unix:number|null;scans:number;files:number;bytes:number;baseline:ManagedChangeCounts;previous:ManagedChangeCounts;examples:[string,"Created"|"MetadataChanged"|"Missing"][];status:"running"|"stopped"|"completed"|"failed";reason:string|null};
export type RuntimeWatchView={active_id:string|null;stopping:boolean;history:RuntimeWatchSummary[]};
export async function runtimeWatchStatus():Promise<RuntimeWatchView>{return demo?{active_id:null,stopping:false,history:[]}:invoke<RuntimeWatchView>("managed_runtime_status");}
export async function startRuntimeWatch(rootId:string):Promise<RuntimeWatchSummary|null>{
  if(demo)throw new Error("演示模式不能启动实际运行观察");
  return invoke<RuntimeWatchSummary|null>("managed_runtime_start",{rootId});
}
export const stopRuntimeWatch=()=>backupCommand<boolean>("managed_runtime_stop");


export async function forgetRuntimeWatch(sessionId:string):Promise<boolean>{
  if(demo)throw new Error("演示模式不能删除观察历史");
  return invoke<boolean>("managed_runtime_forget",{sessionId});
}

export async function finalizeInterruptedRuntimeWatch(sessionId:string):Promise<boolean>{
  if(demo)throw new Error("演示模式不能结案观察历史");
  return invoke<boolean>("managed_runtime_finalize_interrupted",{sessionId});
}

export type InstallRegistrationCandidate={registration_id:string;sources:string[];name:string;publisher:string;version:string;location:string};
export async function installRegistrationCandidates(operationId:string):Promise<InstallRegistrationCandidate[]>{
  if(demo)return [];
  return invoke<InstallRegistrationCandidate[]>("registration_install_candidates",{operationId});
}
export async function attachInstallRegistrationCandidate(operationId:string,registrationId:string):Promise<BoundRoot|null>{
  if(demo)throw new Error("演示模式不能关联实际目录");
  return invoke<BoundRoot|null>("registration_attach_install_candidate",{operationId,registrationId});
}

export type ServiceClueReport={supported:boolean;root_display:string;matches:{name:string;image:string;start_type:number|null;shared_process:boolean}[];matched_total:number;scanned:number;unavailable:number;truncated:boolean;reason:string|null};
export async function probeAppServiceClues(registrationId:string):Promise<ServiceClueReport>{
  if(demo)throw new Error("演示模式不读取实际服务登记");
  return invoke<ServiceClueReport>("app_service_clues",{registrationId});
}

export type TaskClueReport={supported:boolean;root_display:string;matches:{name:string;image:string}[];matched_total:number;scanned:number;folders:number;unavailable:number;truncated:boolean;reason:string|null};
export async function probeAppTaskClues(registrationId:string):Promise<TaskClueReport>{
  if(demo)throw new Error("演示模式不读取实际计划任务");
  return invoke<TaskClueReport>("app_task_clues",{registrationId});
}
