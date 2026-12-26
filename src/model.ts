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
export const demo = !isTauri();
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
export function size(k?: number | null) {
  if (k == null) return "未知";
  if (k < 1024) return k + " KB";
  return k >= 1048576
    ? (k / 1048576).toFixed(2) + " GB"
    : (k / 1024).toFixed(1) + " MB";
}
