<script setup lang="ts">
import { computed, ref, watch } from "vue";
import {
  Boxes,
  LayoutGrid,
  Download,
  Folder,
  ArrowRightLeft,
  History,
  Trash2,
  Settings,
  BookOpen,
  ChevronRight,
  ChevronLeft,
  Search,
  ShieldCheck,
  Camera,
  RefreshCw,
} from "lucide-vue-next";
import {
  demo,
  load,
  resources,
  size,
  captureSnapshot,
  snapshotHistory,
  probeAppRuntime,
  probeAppServiceClues,
  type ServiceClueReport,
  probeAppTaskClues,
  type TaskClueReport,
  type ApplicationProcessProbe,
  type Report,
  type App,
  type BoundRoot,
  managedAppResources,
  type ManagedObservation,
  type SnapshotRow,
} from "./model";
import ObservationPanel from "./ObservationPanel.vue";
import BackupPanel from "./BackupPanel.vue";
import QuarantinePanel from "./QuarantinePanel.vue";
import MigrationPanel from "./MigrationPanel.vue";
import ManagedPanel from "./ManagedPanel.vue";
import AuditPanel from "./AuditPanel.vue";
import PreferencesPanel from "./PreferencesPanel.vue";
const page = ref<"inventory" | "observation" | "backup" | "quarantine" | "migration" | "managed" | "audit" | "preferences">("inventory"),
  data = ref<Report>({ apps: [], warnings: [] }),
  busy = ref(false),
  failed = ref(false),
  current = ref<App>(),
  query = ref(""),
  sort = ref("默认排序"),
  scope = ref("全部来源"),
  tab = ref("资源清单"),
  owner = ref("全部归属"),
  snapshots = ref<SnapshotRow[]>([]),
  historyBusy = ref(false),
  historyError = ref(""),
  captureBusy = ref(false),
  captureError = ref("");
let generation = 0;
async function loadHistory(a: App) {
  const gen = generation;
  historyBusy.value = true;
  historyError.value = "";
  try {
    const rows = await snapshotHistory(a);
    if (gen === generation && current.value === a) snapshots.value = rows;
  } catch (e) {
    if (gen !== generation || current.value !== a) return;
    snapshots.value = [];
    historyError.value = String(e);
  } finally {
    if (gen === generation) historyBusy.value = false;
  }
}
watch([current, tab], () => {
  generation++;
  snapshots.value = [];
  historyBusy.value = false;
  historyError.value = "";
  captureError.value = "";
  const a = current.value;
  if (tab.value !== "快照预览" || !a || demo || !a.registration_id) return;
  loadHistory(a);
});
async function capture() {
  const a = current.value;
  if (!a || demo || !a.registration_id || captureBusy.value) return;
  captureBusy.value = true;
  captureError.value = "";
  try {
    await captureSnapshot(a);
    if (current.value !== a) return;
    await loadHistory(a);
  } catch (e) {
    if (current.value === a) captureError.value = String(e);
  } finally {
    captureBusy.value = false;
  }
}
function localDate(at: number) {
  return new Date(at * 1000).toLocaleString();
}
const runtimeProbe=ref<ApplicationProcessProbe|null>(null),runtimeBusy=ref(false),runtimeError=ref("");
const serviceClues=ref<ServiceClueReport|null>(null),serviceBusy=ref(false),serviceError=ref("");
const taskClues=ref<TaskClueReport|null>(null),taskBusy=ref(false),taskError=ref("");
const appResourceSummaries=ref<ManagedObservation[]|null>(null),appResourcesBusy=ref(false),appResourcesError=ref("");
let runtimeEpoch=0;
watch(current,()=>{runtimeEpoch++;runtimeProbe.value=null;runtimeBusy.value=false;runtimeError.value="";serviceClues.value=null;serviceBusy.value=false;serviceError.value="";taskClues.value=null;taskBusy.value=false;taskError.value="";appResourceSummaries.value=null;appResourcesBusy.value=false;appResourcesError.value="";});
async function checkAppResources(){
  const a=current.value,epoch=runtimeEpoch;
  if(!a?.registration_id||demo||appResourcesBusy.value)return;
  appResourceSummaries.value=null;appResourcesBusy.value=true;appResourcesError.value="";
  try{
    const r=await managedAppResources(a.registration_id);
    if(epoch===runtimeEpoch&&current.value===a)appResourceSummaries.value=r.filter(row=>row.root.registration_id===a.registration_id);
  }catch(e){if(epoch===runtimeEpoch)appResourcesError.value=String(e);}
  finally{if(epoch===runtimeEpoch)appResourcesBusy.value=false;}
}
async function checkRuntime(){
  const a=current.value,epoch=runtimeEpoch;
  if(!a?.registration_id||demo||runtimeBusy.value)return;
  tab.value="运行依赖";runtimeProbe.value=null;runtimeBusy.value=true;runtimeError.value="";
  try{const r=await probeAppRuntime(a.registration_id);if(epoch===runtimeEpoch&&current.value===a)runtimeProbe.value=r;}
  catch(e){if(epoch===runtimeEpoch)runtimeError.value=String(e);}
  finally{if(epoch===runtimeEpoch)runtimeBusy.value=false;}
}
async function checkServiceClues(){
  const a=current.value,epoch=runtimeEpoch;
  if(!a?.registration_id||demo||serviceBusy.value)return;
  tab.value="运行依赖";serviceClues.value=null;serviceBusy.value=true;serviceError.value="";
  try{const r=await probeAppServiceClues(a.registration_id);if(epoch===runtimeEpoch&&current.value===a)serviceClues.value=r;}
  catch(e){if(epoch===runtimeEpoch)serviceError.value=String(e);}
  finally{if(epoch===runtimeEpoch)serviceBusy.value=false;}
}
async function checkTaskClues(){
  const a=current.value,epoch=runtimeEpoch;
  if(!a?.registration_id||demo||taskBusy.value)return;
  tab.value="运行依赖";taskClues.value=null;taskBusy.value=true;taskError.value="";
  try{const r=await probeAppTaskClues(a.registration_id);if(epoch===runtimeEpoch&&current.value===a)taskClues.value=r;}
  catch(e){if(epoch===runtimeEpoch)taskError.value=String(e);}
  finally{if(epoch===runtimeEpoch)taskBusy.value=false;}
}
function serviceStartLabel(v:number|null){return v===2?"自动":v===3?"按需":v===4?"已禁用":v===0?"引导":v===1?"系统":"未知";}
const managedRegistrationId=ref<string|null>(null);
const workflowApp=ref<App>();
const workflowRootId=ref(''),installGuideError=ref('');
let installGuideEpoch=0;
watch(page,()=>{installGuideEpoch++;installGuideError.value='';});
const workflowAuditId=ref("");
const sections = ["资源清单", "运行依赖", "快照预览", "迁移与迁回"];
async function refresh() {
  busy.value = true;
  failed.value = false;
  try {
    data.value = await load();
  } catch (e) {
    failed.value = true;
    data.value = { apps: [], warnings: [String(e)] };
  } finally {
    busy.value = false;
  }
}
refresh();
function open(a?: App) {
  workflowApp.value = undefined;
  page.value = "inventory";
  current.value = a;
  tab.value = sections[0];
  owner.value = "全部归属";
}
function openObservation() {
  workflowApp.value = undefined;
  page.value = "observation";
  current.value = undefined;
}
function openBackup(a?:App,preferredRootId=""){workflowApp.value=a;workflowRootId.value=preferredRootId;page.value="backup";current.value=undefined;}
async function openInstallBaseline(root:BoundRoot){
  if(demo||page.value!=="observation"||root.shared||!root.registration_id||!root.id)return;
  const epoch=++installGuideEpoch;installGuideError.value="";
  try{
    const report=await load();if(epoch!==installGuideEpoch||page.value!=="observation")return;
    const matches=report.apps.filter(a=>a.registration_id===root.registration_id);
    if(matches.length!==1||matches[0].name!==root.app_name){throw new Error("当前登记身份已变化，请重新核对应用及目录。");}
    data.value=report;openBackup(matches[0],root.id);
  }catch(e){if(epoch===installGuideEpoch&&page.value==="observation")installGuideError.value=String(e);}
}
function openQuarantine(a?:App,auditId=""){workflowApp.value=a;workflowAuditId.value=auditId;page.value="quarantine";current.value=undefined;}
function openMigration(){workflowApp.value=undefined;page.value="migration";current.value=undefined;}
function openManaged(a?:App){workflowApp.value=undefined;managedRegistrationId.value=a?.registration_id??null;page.value="managed";current.value=undefined;}
function openAudit(){workflowApp.value=undefined;page.value="audit";current.value=undefined;}
function openPreferences(){workflowApp.value=undefined;page.value="preferences";current.value=undefined;}
const list = computed(() => {
  const arr = data.value.apps.filter(
    (a) =>
      [a.name, a.publisher, a.location]
        .join(" ")
        .toLowerCase()
        .includes(query.value.trim().toLowerCase()) &&
      (scope.value === "全部来源" ||
        a.sources.some((s) => s.startsWith(scope.value))),
  );
  if (sort.value === "占用优先")
    arr.sort((a, b) => (b.kib ?? -1) - (a.kib ?? -1));
  if (sort.value === "名称排序")
    arr.sort((a, b) => a.name.localeCompare(b.name));
  return arr;
});
const rows = computed(() => (current.value ? resources(current.value) : []));
const visible = computed(() =>
  rows.value.filter((r) =>
    tab.value === "运行依赖"
      ? r.name === "运行依赖"
      : owner.value === "全部归属" || r.owner === owner.value,
  ),
);
const known = computed(() => data.value.apps.filter((a) => a.kib != null));
const total = computed(() => known.value.reduce((n, a) => n + (a.kib ?? 0), 0));
const protectedCount = computed(
  () => rows.value.filter((r) => r.owner !== "专属资源").length,
);
const nav = [
  ["托管安装", Download],
  ["资源追踪", Folder],
  ["数据迁移", ArrowRightLeft],
  ["快照与还原", History],
  ["卸载与回收站", Trash2],
  ["操作日志", BookOpen],
  ["偏好设置", Settings],
] as const;
function hue(s: string) {
  return ([...s].reduce((n, c) => n + c.charCodeAt(0), 0) * 47) % 360;
}
</script>
<template>
  <aside>
    <header>
      <Boxes class="logo" :size="30" />
      <div><b>AppNest</b><small>应用资源管理器</small></div>
    </header>
    <small>资源管理</small>
    <button :class="{ active: page === 'inventory' }" @click="open()">
      <LayoutGrid />全部应用
    </button>
    <template v-for="[label, icon] in nav" :key="label"
      ><small v-if="label === '操作日志'">系统</small
      ><button
        v-if="label === '托管安装'"
        :class="{ active: page === 'observation' }"
        @click="openObservation"
      >
        <component :is="icon" />{{ label }}
      </button>
      <button v-else-if="label === '操作日志'" :class="{ active: page === 'audit' }" @click="openAudit">
        <component :is="icon" />{{ label }}
      </button>
      <button v-else-if="label === '偏好设置'" :class="{ active: page === 'preferences' }" @click="openPreferences">
        <component :is="icon" />{{ label }}
      </button>
      <button v-else-if="label === '资源追踪'" :class="{ active: page === 'managed' }" @click="openManaged()">
        <component :is="icon" />{{ label }}
      </button>
      <button v-else-if="label === '数据迁移'" :class="{ active: page === 'migration' }" @click="openMigration">
        <component :is="icon" />{{ label }}
      </button>
      <button v-else-if="label === '卸载与回收站'" :class="{ active: page === 'quarantine' }" @click="openQuarantine()">
        <component :is="icon" />{{ label }}
      </button>
      <button v-else-if="label === '快照与还原'" :class="{ active: page === 'backup' }" @click="openBackup()">
        <component :is="icon" />{{ label }}
      </button>
      <button v-else disabled title="基础版暂未开放">
        <component :is="icon" />{{ label }}
      </button></template
    >
    <footer><ShieldCheck />显式确认 · 不自动删除 · v0.1</footer>
  </aside>
  <main>
    <div class="mode">
      {{ demo ? "演示数据 · 未读取本机" : "本机模式 · 受控文件操作" }}
    </div>
    <section v-if="workflowApp && (page === 'backup' || page === 'quarantine')">
      <button class="back" @click="open(workflowApp)"><ChevronLeft />返回应用详情</button>
      <h2>{{ page === "backup" ? (workflowRootId ? "安装后内容基线向导" : "重置向导") : "卸载向导" }} · {{ workflowApp.name }}</h2>
      <p>登记安装路径：{{ workflowApp.location || "未知" }}</p>
      <p v-if="page === 'backup'">恢复初始状态需要此前创建的文件内容备份。使用关联目录的内容基线可直接定位并验证备份和原位置；没有初始备份则无法重置到初始状态。元数据快照不能代替文件备份。</p>
      <p v-else>请先备份必要数据并关闭应用，优先识别登记中的普通卸载器 EXE 或正规 Windows Installer 产品，确认启动并等待退出；不支持的参数命令或特殊产品可打开 Windows 已安装应用设置，或手动选择可信 EXE。卸载完成后，可明确选择残留文件进行隔离。</p>
      <p>应用名称和登记路径仅供核对，文件范围须在原生对话框中独立选择、核验并确认；不会自动清除未知数据。</p>
    </section>
    <p v-if="page === 'observation' && installGuideError" class="warning" role="alert">{{ installGuideError }}</p>
    <ObservationPanel v-if="page === 'observation'" @baseline="openInstallBaseline" />
    <BackupPanel v-else-if="page === 'backup'" :key="(workflowApp?.registration_id || 'manual')+workflowRootId" :app="workflowApp" :preferred-root-id="workflowRootId" @manage="openManaged(workflowApp)" />
    <QuarantinePanel v-else-if="page === 'quarantine'" :key="workflowAuditId || workflowApp?.registration_id || 'manual'" :app="workflowApp" :audit-id="workflowAuditId" />
    <MigrationPanel v-else-if="page === 'migration'" />
    <ManagedPanel v-else-if="page === 'managed'" :apps="data.apps" :initial-registration-id="managedRegistrationId" />
    <AuditPanel v-else-if="page === 'audit'" @residual="(id)=>openQuarantine(undefined,id)" />
    <PreferencesPanel v-else-if="page === 'preferences'" />
    <template v-else-if="!current">
      <header>
        <h1>全部应用</h1>
        <button :disabled="busy" @click="refresh"><RefreshCw />刷新列表</button
        ><button class="blue" @click="openObservation">＋ 托管安装</button>
      </header>
      <p>查看已登记的桌面应用及其资源线索</p>
      <details v-if="data.warnings.length" open class="warning">
        <summary>
          {{
            failed || !data.apps.length
              ? "查询失败或结果不完整"
              : "部分查询失败"
          }}
          · {{ data.warnings.length }} 条提示
        </summary>
        <div v-for="w in data.warnings">{{ w }}</div>
      </details>
      <section v-if="!failed && !busy">
        <b>应用与存储概览</b>
        <div class="stats">
          <div
            v-for="[n, label] in [
              [data.apps.length, '已识别应用'],
              [known.length ? size(total) : '未知', '已知估算合计'],
              [data.apps.length - known.length, '占用未知'],
              [data.apps.filter((a) => a.location).length, '登记安装路径'],
            ]"
          >
            <strong>{{ n }}</strong
            ><small>{{ label }}</small>
          </div>
        </div>
        <div class="bar">
          <i
            :style="{
              width: (100 * known.length) / (data.apps.length || 1) + '%',
            }"
          />
        </div>
        <small
          >提供估算大小的应用 {{ known.length }} / {{ data.apps.length }} ·
          不代表磁盘实测值</small
        >
      </section>
      <header>
        <b>应用列表　{{ list.length }}</b
        ><label
          ><Search /><input
            v-model="query"
            placeholder="搜索应用、发布者或路径"
        /></label>
        <select v-model="scope">
          <option>全部来源</option>
          <option>HKLM</option>
          <option>HKCU</option>
        </select>
        <select v-model="sort">
          <option>默认排序</option>
          <option>名称排序</option>
          <option>占用优先</option>
        </select>
      </header>
      <section class="table">
        <div class="row head">
          <span>应用名称</span><span>估算占用</span><span>登记路径</span
          ><span>状态</span>
        </div>
        <button class="row" v-for="a in list" @click="open(a)">
          <header>
            <em :style="{ background: 'hsl(' + hue(a.name) + ' 60% 43%)' }">{{
              a.name[0]
            }}</em>
            <div>
              <b>{{ a.name }}</b
              ><small
                >{{ a.publisher || "未知发布者" }} ·
                {{ a.version || "未知版本" }}</small
              >
            </div>
          </header>
          <span>{{ size(a.kib) }}</span
          ><span :title="a.location">{{ a.location || "未知" }}</span
          ><span
            ><mark>{{ demo ? "演示" : "未托管" }}</mark></span
          ><ChevronRight />
        </button>
        <p v-if="!list.length">
          {{
            busy
              ? "正在查询…"
              : failed
                ? "无法读取清单，请重试"
                : data.apps.length
                  ? "没有匹配的应用"
                  : "未读取到应用"
          }}
        </p>
      </section>
    </template>
    <template v-else>
      <button class="back" @click="open()"><ChevronLeft />全部应用</button>
      <header>
        <em :style="{ background: 'hsl(' + hue(current.name) + ' 60% 43%)' }">{{
          current.name[0]
        }}</em>
        <div class="grow">
          <h1>{{ current.name }}</h1>
          <small
            >{{ current.publisher }} · {{ current.version }} ·
            {{ current.sources.join("，") }}</small
          >
        </div>
        <button :disabled="demo||runtimeBusy||!current.registration_id" @click="checkRuntime">检查运行状态</button>
        <button @click="openBackup(current)">重置</button><button @click="openQuarantine(current)">卸载</button>
      </header>
      <div class="cards">
        <section>
          <b>估算占用</b><strong>{{ size(current.kib) }}</strong>
          <div class="bar">
            <i
              v-for="r in rows"
              :style="{
                width: (100 * (r.kib ?? 0)) / (current.kib || 1) + '%',
              }"
            />
          </div>
          <small>{{
            demo ? "程序文件 · 缓存 · 配置与工作区" : "登记值 · 尚未扫描目录"
          }}</small>
        </section>
        <section>
          <b>应用快照</b>
          <p>登记元数据快照不包含文件内容；重置需要此前创建的内容备份。</p><button @click="openBackup(current)">管理文件备份</button>
          <button @click="tab = '快照预览'"><Camera />查看快照预览</button>
          <button @click="openManaged(current)">管理关联目录</button>
        </section>
      </div>
      <nav>
        <button
          v-for="s in sections"
          :class="{ chosen: s === tab }"
          @click="tab = s"
        >
          {{ s }}
        </button>
      </nav>
      <section v-if="tab === '快照预览'">
        <h2>登记元数据快照预览</h2>
        <p>
          清单共 {{ rows.length }} 项，专属候选
          {{ rows.length - protectedCount }} 项，默认保护
          {{ protectedCount }} 项。
        </p>
        <p>仅预览元数据，未创建备份，无法用于还原。</p>
        <button
          :disabled="
            demo || !current.registration_id || captureBusy || historyBusy
          "
          @click="capture"
        >
          {{ captureBusy ? "正在采集…" : "创建快照" }}
        </button>
        <p v-if="captureError" class="warning">{{ captureError }}</p>
        <p>
          快照只记录 AppNest 元数据数据库中的登记信息，不备份任何文件，也不支持还原。
        </p>
        <h2>快照历史</h2>
        <p v-if="historyBusy">正在加载快照历史…</p>
        <p v-else-if="historyError" class="warning">
          快照历史加载失败：{{ historyError }}
        </p>
        <p v-else-if="!snapshots.length">暂无快照记录</p>
        <template v-else>
          <div class="resource head">
            <span>快照 ID</span><span>采集时间</span>
          </div>
          <div
            class="resource"
            v-for="[id, at] in snapshots"
            :key="id"
          >
            <div>
              <b>#{{ id }}</b>
            </div>
            <span>{{ localDate(at) }}</span>
          </div>
        </template>
      </section>
      <section v-else-if="tab === '迁移与迁回'">
        <h2>Junction 迁移与迁回</h2>
        <p>登记路径　{{ current.location || "未知" }}</p>
        <p>
          需先核验本地 NTFS 卷、进程占用、目录链接和副本完整性。当前未执行检查。
        </p>
        <button class="blue" @click="openMigration">打开迁移管理</button>
      </section>
      <template v-else>
        <section v-if="tab === '运行依赖'">
          <header><h2>应用运行状态</h2><button :disabled="demo||runtimeBusy||!current.registration_id" @click="checkRuntime">检查应用运行进程</button></header>
          <p>只读检查当前登记安装目录内的进程镜像路径，不读取命令行、不会结束进程。检测到进程时，受控重置与卸载会要求先关闭应用。</p>
          <p v-if="demo">演示模式不读取本机进程。</p>
          <p v-if="runtimeBusy">正在检查…</p>
          <p v-if="runtimeError" class="warning">{{runtimeError}}</p>
          <div v-if="runtimeProbe">
            <p v-if="!runtimeProbe.supported">{{runtimeProbe.reason}}</p>
            <template v-else>
              <p v-if="runtimeProbe.matched_total" class="warning">发现 {{runtimeProbe.matched_total}} 个安装路径范围内的运行进程，请关闭相关程序再操作。</p>
              <p v-else>未发现可核验的路径匹配进程；不代表所有子进程或服务已经停止。</p>
              <p>检查 {{runtimeProbe.scanned}} 项 · 路径不可读 {{runtimeProbe.unavailable}} · {{runtimeProbe.truncated?"达到扫描上限":"扫描已结束"}}</p>
              <p v-for="p in runtimeProbe.matches" :key="p.pid">PID {{p.pid}} · 父PID线索 {{p.parent_pid}}<br/>{{p.image}}</p>
            </template>
          </div>
        </section>
        <section v-if="tab === '运行依赖'">
          <header><h2>关联服务登记线索</h2><button :disabled="demo||serviceBusy||!current.registration_id" @click="checkServiceClues">检查关联服务登记</button></header>
          <p>仅只读匹配当前登记安装目录范围内的明确服务 EXE 路径。不显示命令行参数，不读取文件内容，不启动、停止、禁用或删除服务。发现线索不代表独占归属、运行状态或可清理。</p>
          <p v-if="serviceBusy">正在检查服务登记…</p><p v-if="serviceError" class="warning">{{serviceError}}</p>
          <div v-if="serviceClues">
            <p v-if="!serviceClues.supported">{{serviceClues.reason}}</p>
            <template v-else>
              <p v-if="serviceClues.matched_total">发现 {{serviceClues.matched_total}} 项服务路径线索（默认保护）</p>
              <p v-else>未找到明确路径线索，不代表没有关联服务。</p>
              <p>检查 {{serviceClues.scanned}} 项 · 不可确认 {{serviceClues.unavailable}} · {{serviceClues.truncated?"达到扫描上限":"本次枚举结束"}}</p>
              <p v-if="serviceClues.matched_total>serviceClues.matches.length">仅显示 {{serviceClues.matches.length}} 项匹配线索。</p>
              <p v-for="r in serviceClues.matches" :key="r.name">{{r.name}} · {{serviceStartLabel(r.start_type)}} · {{r.shared_process?"共享进程线索":"独立进程配置"}} · 保护<br/>{{r.image}}</p>
            </template>
          </div>
        </section>
        <section v-if="tab === '运行依赖'">
          <header><h2>关联计划任务线索</h2><button :disabled="demo||taskBusy||!current.registration_id" @click="checkTaskClues">检查关联计划任务</button></header>
          <p>仅只读匹配当前登记安装目录中的明确执行程序路径，不读取参数、用户身份、触发器或完整配置，不执行、禁用或删除任务。所有线索默认保护。</p>
          <p v-if="taskBusy">正在检查计划任务…</p><p v-if="taskError" class="warning">{{taskError}}</p>
          <div v-if="taskClues">
            <p v-if="!taskClues.supported">{{taskClues.reason}}</p>
            <template v-else>
              <p v-if="taskClues.matched_total">发现 {{taskClues.matched_total}} 项计划任务路径线索（默认保护）</p>
              <p v-else>未找到明确路径线索，不代表没有关联计划任务。</p>
              <p>检查 {{taskClues.scanned}} 项 · {{taskClues.folders}} 个文件夹 · 不可确认 {{taskClues.unavailable}} · {{taskClues.truncated?"达到扫描上限":"本次枚举结束"}}</p>
              <p v-if="taskClues.matched_total>taskClues.matches.length">仅显示 {{taskClues.matches.length}} 项匹配线索。</p>
              <p v-for="r in taskClues.matches" :key="r.name">{{r.name}} · 保护<br/>{{r.image}}</p>
            </template>
          </div>
        </section>
        <section v-if="tab === '资源清单' && !demo">
          <header><h2>已确认关联目录</h2><button :disabled="!current.registration_id||appResourcesBusy" @click="checkAppResources">{{appResourceSummaries===null?"读取关联资源":"刷新关联资源"}}</button></header>
          <p>读取本地已有的手动确认关联与最近观察记录，不扫描实际目录，也不把观察大小计入登记估算或当前磁盘占用。所有关联默认保护。</p>
          <p v-if="appResourcesBusy">正在读取关联记录…</p><p v-if="appResourcesError" class="warning">{{appResourcesError}}</p>
          <template v-if="appResourceSummaries!==null">
            <p v-if="!appResourceSummaries.length">无此应用的已确认关联目录。尚未排除其他相关数据。</p>
            <div v-for="row in appResourceSummaries" :key="row.root.id">
              <p><b>{{row.root.root_display}}</b> · <mark>{{row.root.shared?"共享目录线索 · 保护":"关联已确认 · 归属未知 · 保护"}}</mark></p>
              <p v-if="row.actual_root">最近核验实际目标：{{row.actual_root}}（历史记录）</p>
              <p v-if="!row.scans||row.last_unix===null">尚未观察，文件数及占用未知。</p>
              <template v-else>
                <p>最近观察：{{localDate(row.last_unix)}} · {{row.files}} 个文件 · {{row.bytes.toLocaleString()}} 字节（非实时）</p>
                <p>相对观察基线：新增 {{row.baseline.created}} · 变化 {{row.baseline.changed}} · 缺失 {{row.baseline.missing}}</p>
              </template>
            </div>
          </template>
          <button @click="openManaged(current)">前往资源追踪</button>
        </section>
        <header>
          <b>{{ tab }}　{{ visible.length }}</b
          ><select v-if="tab === '资源清单'" v-model="owner">
            <option
              v-for="o in [
                '全部归属',
                '专属资源',
                '共享资源',
                '用户数据',
                '不确定',
              ]"
            >
              {{ o }}
            </option>
          </select>
        </header>
        <section class="table">
          <div class="resource head">
            <span>资源 / 原始路径</span><span>占用</span><span>实际路径</span
            ><span>归属</span><span>策略</span>
          </div>
          <div class="resource" v-for="r in visible">
            <div>
              <b>{{ r.name }}</b
              ><small>{{ r.original }}</small>
            </div>
            <span>{{ size(r.kib) }}</span
            ><span>{{ r.actual || "未核验" }}</span
            ><span
              ><mark
                :class="{
                  green: r.owner === '专属资源',
                  amber: r.owner === '用户数据',
                }"
                >{{ r.owner }}</mark
              ></span
            ><span>{{ r.owner === "专属资源" ? "待复核" : "保护" }}</span>
          </div>
          <p v-if="!visible.length">
            {{ tab === "运行依赖" ? "尚未检测运行依赖" : "此分类暂无资源" }}
          </p>
        </section>
        <p>
          共享资源、用户数据和不确定项默认受保护。登记信息无法证明独占归属。
        </p>
      </template></template
    >
  </main>
</template>
