<script setup lang="ts">
import { onMounted, ref } from "vue";
import { demo, chooseObservationRoot, beginObservation, finishObservation, cancelObservation, activeObservation, observationHistory, type InstallObservationSummary } from "./model";
const selected = ref<string | null>(null);
const active = ref<InstallObservationSummary | null>(null);
const history = ref<InstallObservationSummary[]>([]);
const busy = ref(false);
const error = ref("");
const labels = { pending: "观察中", completed: "观察完成", failed: "观察失败", cancelled: "已取消" };
async function run(action: () => Promise<void>) {
  if (busy.value) return;
  busy.value = true;
  error.value = "";
  try { await action(); } catch (e) { error.value = String(e); } finally { busy.value = false; }
}
async function refresh() {
  await run(async () => {
    active.value = await activeObservation();
    if (active.value) selected.value = active.value.root_display;
    history.value = await observationHistory();
  });
}
async function choose() {
  await run(async () => { const root = await chooseObservationRoot(); if (root !== null) selected.value = root; });
}
async function begin() {
  await run(async () => { active.value = await beginObservation(); selected.value = active.value.root_display; history.value = await observationHistory(); });
}
async function finish() {
  await run(async () => { const result = await finishObservation(); active.value = null; if (result.status === "failed") error.value = result.reason || "观察失败"; history.value = await observationHistory(); });
}
async function cancel() {
  await run(async () => { await cancelObservation(); active.value = null; history.value = await observationHistory(); });
}
onMounted(refresh);
</script>
<template>
  <header><h1>托管安装 · 观察模式</h1><button :disabled="busy" @click="refresh">刷新历史</button></header>
  <section>
    <p>选择已经存在的安装目标目录，明确开始观察，再由你自行运行安装程序，安装结束后点击完成观察。仅记录目录前后元数据，不启动程序、不备份文件、不证明归属。</p>
    <p v-if="demo">演示模式：不会扫描你的电脑。</p>
    <p>观察目录：{{ selected || '尚未选择' }}</p>
    <header>
      <button :disabled="demo || busy || !!active" @click="choose">选择观察目录</button>
      <button class="blue" :disabled="demo || busy || !selected || !!active" @click="begin">开始观察</button>
      <button :disabled="demo || busy || !active" @click="finish">完成观察</button>
      <button :disabled="demo || busy || !active" @click="cancel">取消观察</button>
    </header>
    <p v-if="active">观察中 · {{ active.operation_id }}</p>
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