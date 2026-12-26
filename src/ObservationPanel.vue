<script setup lang="ts">
import { onMounted, ref } from "vue";
import { demo, chooseObservationRoot, beginObservation, finishObservation, cancelObservation, activeObservation, observationHistory, chooseInstaller, launchSelectedInstaller, installerPoll, type InstallObservationSummary, type InstallerCandidate, type InstallerLaunchAudit } from "./model";
const selected = ref<string | null>(null);
const active = ref<InstallObservationSummary | null>(null);
const history = ref<InstallObservationSummary[]>([]);
const candidate = ref<InstallerCandidate | null>(null);
const audit = ref<InstallerLaunchAudit | null>(null);
const busy = ref(false);
const error = ref("");
const labels = { pending: "观察中", completed: "观察完成", failed: "观察失败", cancelled: "已取消" };
function runningOf(a: InstallerLaunchAudit) {
  const o = a.outcome;
  return typeof o === "object" && o !== null && "Running" in o ? o.Running : null;
}
function exitedOf(a: InstallerLaunchAudit) {
  const o = a.outcome;
  return typeof o === "object" && o !== null && "Exited" in o ? o.Exited : null;
}
function failedOf(a: InstallerLaunchAudit) {
  const o = a.outcome;
  return typeof o === "object" && o !== null && "LaunchFailed" in o ? o.LaunchFailed : null;
}
function isHeld() {
  return !!audit.value && (audit.value.outcome === "Prepared" || runningOf(audit.value) !== null);
}
async function run(action: () => Promise<void>) {
  if (busy.value) return;
  busy.value = true;
  error.value = "";
  try { await action(); } catch (e) { error.value = String(e); } finally { busy.value = false; }
}
async function refresh() {
  await run(async () => {
    active.value = await activeObservation();
    if (active.value) {
      selected.value = active.value.root_display;
      audit.value = await installerPoll();
    }
    history.value = await observationHistory();
  });
}
async function choose() {
  await run(async () => { const root = await chooseObservationRoot(); if (root !== null) selected.value = root; });
}
async function begin() {
  await run(async () => { candidate.value = null; audit.value = null; active.value = await beginObservation(); selected.value = active.value.root_display; history.value = await observationHistory(); });
}
async function finish() {
  await run(async () => { const result = await finishObservation(); active.value = null; candidate.value = null; audit.value = null; if (result.status === "failed") error.value = result.reason || "观察失败"; history.value = await observationHistory(); });
}
async function cancel() {
  await run(async () => { await cancelObservation(); active.value = null; candidate.value = null; audit.value = null; history.value = await observationHistory(); });
}
async function pickInstaller() {
  await run(async () => { const picked = await chooseInstaller(); if (picked !== null) candidate.value = picked; });
}
async function launch() {
  await run(async () => { audit.value = await launchSelectedInstaller(); });
}
async function poll() {
  await run(async () => { if (!active.value) return; audit.value = await installerPoll(); });
}
onMounted(refresh);
</script>
<template>
  <header><h1>托管安装 · 观察模式</h1><button :disabled="busy" @click="refresh">刷新历史</button></header>
  <section>
    <p>选择已经存在的安装目标目录，明确开始观察，然后你可以点击“运行安装器”经系统原生确认启动选定的安装包，或继续自行手动运行安装程序；安装结束后点击完成观察。仅记录目录前后元数据，不会自动启动程序、不备份文件、不证明归属。实际安装的 EXE 可能在观察目录之外发生变化，观察结果不覆盖这些内容，也不提供所有权或备份保障。</p>
    <p v-if="demo">演示模式：不会扫描你的电脑。</p>
    <p>观察目录：{{ selected || '尚未选择' }}</p>
    <header>
      <button :disabled="demo || busy || !!active" @click="choose">选择观察目录</button>
      <button class="blue" :disabled="demo || busy || !selected || !!active" @click="begin">开始观察</button>
      <button :disabled="demo || busy || !active || isHeld()" @click="finish">完成观察</button>
      <button :disabled="demo || busy || !active || isHeld()" @click="cancel">取消观察</button>
      <button :disabled="demo || busy || !active || !!audit" @click="pickInstaller">选择安装器</button>
      <button class="blue" :disabled="demo || busy || !active || !!audit || !candidate" @click="launch">运行安装器</button>
      <button :disabled="demo || busy || !active" @click="poll">刷新安装器状态</button>
    </header>
    <p v-if="active">观察中 · {{ active.operation_id }}</p>
    <div v-if="candidate">
      <h2>已选安装器</h2>
      <p>完整路径：{{ candidate[0] }}</p>
      <p>大小：{{ candidate[1] }} 字节</p>
      <p>SHA-256：{{ candidate[2] }}</p>
    </div>
    <div v-if="audit">
      <h2>安装器启动记录</h2>
      <p>{{ audit.installer_display }}</p>
      <p>{{ audit.bytes }} 字节 · {{ audit.sha256 }}</p>
      <p v-if="audit.outcome === 'Prepared'">已准备：等待你点击“运行安装器”，程序不会自动启动。</p>
      <template v-if="runningOf(audit)">
        <p>运行中 · PID {{ runningOf(audit)?.pid }}</p>
        <p>最后记录于 {{ new Date((runningOf(audit)?.started_unix || 0) * 1000).toLocaleString() }}；仅为已记录的状态，不构成对子进程或整个安装过程的确认。</p>
      </template>
      <template v-if="exitedOf(audit)">
        <p>已退出 · PID {{ exitedOf(audit)?.pid }} · 退出码 {{ exitedOf(audit)?.exit_code }}</p>
        <p class="warning">警告：即使退出码为 0，也不代表安装已经完成。</p>
      </template>
      <template v-if="failedOf(audit)">
        <p class="warning">启动失败：{{ failedOf(audit)?.reason }}</p>
      </template>
    </div>
    <p v-if="busy">正在处理，请稍候…</p>
    <p v-if="error" role="alert" class="warning">{{ error }}</p>
  </section>
  <section>
    <h2>观察审计历史</h2>
    <p>重启前未完成的记录仍保留，但当前版本不会自动继续旧会话。</p>
    <p v-if="!history.length">暂无观察记录</p>
    <div v-for="entry in history" :key="entry.operation_id">
      <b>{{ labels[entry.status] }}</b> · {{ new Date(entry.started_unix * 1000).toLocaleString() }}
      <p>{{ entry.root_display }}</p>
      <p v-if="entry.status === 'completed'">新增 {{ entry.created }} · 元数据变化 {{ entry.metadata_changed }} · 缺失 {{ entry.missing }}</p>
      <p v-if="entry.reason">{{ entry.reason }}</p>
    </div>
  </section>
</template>