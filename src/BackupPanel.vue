<script setup lang="ts">
import { computed,onMounted,ref } from "vue";
import { demo,chooseBackupSource,chooseBackupVault,chooseBackupCapture,chooseRestoreDestination,
  createContentBackup,verifyContentBackup,restoreContentBackup,chooseOriginalTarget,previewOriginalRestore,restoreMissing,prepareConflictRestore,commitConflictRestore,type OriginalRestorePreview,type ContentBackupSummary,managedList,appBaselineHistory,captureAppBaseline,selectAppBaseline,type App,type AppContentBaseline,type ManagedObservation,applyBoundReset,type BoundResetOutcome } from "./model";
const props=defineProps<{app?:App;preferredRootId?:string}>();
const emit=defineEmits<{manage:[]}>();
const registrationId=computed(()=>props.app?.registration_id||"");
const roots=ref<ManagedObservation[]>([]),baselines=ref<AppContentBaseline[]>([]),rootId=ref(props.preferredRootId||""),boundCapture=ref("");
const eligible=computed(()=>roots.value.filter(r=>r.root.registration_id===registrationId.value&&!r.root.shared));
async function refreshBaselines(){
  if(!registrationId.value)return;
  const [all,history]=await Promise.all([managedList(),appBaselineHistory(registrationId.value)]);
  roots.value=all;baselines.value=history;
  if(!eligible.value.some(r=>r.root.id===rootId.value))rootId.value=props.preferredRootId?"":eligible.value[0]?.root.id||"";
}
async function captureBaseline(){await run(async()=>{
  if(!registrationId.value||!rootId.value)return;
  const value=await captureAppBaseline(registrationId.value,rootId.value);
  if(value)await refreshBaselines();
});}
async function selectBaseline(row:AppContentBaseline){await run(async()=>{
  if(!registrationId.value)return;
  // Selection failure must not leave any prior writable preview visible.
  resetReceipt.value=null;boundCapture.value="";capture.value=null;original.value=null;verified.value=null;restored.value=null;preview.value=null;prepared.value=null;missingReceipt.value=null;conflictReceipt.value=null;
  const value=await selectAppBaseline(registrationId.value,row.capture_id);
  if(value){verified.value=value[0];capture.value=value[0][1];original.value=value[1];boundCapture.value=row.capture_id;}
});}
onMounted(()=>{if(!demo&&registrationId.value)void run(refreshBaselines);});
const source=ref<string|null>(null), vault=ref<string|null>(null), capture=ref<string|null>(null), destination=ref<string|null>(null);
const original=ref<string|null>(null),preview=ref<OriginalRestorePreview|null>(null),missingReceipt=ref<[number,string]|null>(null),prepared=ref<[number,string]|null>(null),conflictReceipt=ref<[number,string]|null>(null);
const resetReceipt=ref<BoundResetOutcome|null>(null);
const canReset=computed(()=>!!boundCapture.value&&!!preview.value&&preview.value[2]<=100&&preview.value[3]<=20&&preview.value[3]===(preview.value[6]??0)&&preview.value[2]+preview.value[3]>0);
async function resetKnownFiles(){if(!canReset.value)return;await run(async()=>{
  resetReceipt.value=null;preview.value=null;prepared.value=null;missingReceipt.value=null;conflictReceipt.value=null;
  resetReceipt.value=await applyBoundReset();
});}
const dispositions={MissingCandidate:"缺失候选",Conflict:"冲突（保护）",ExtraProtected:"额外文件（保护）"};
const verified=ref<ContentBackupSummary|null>(null), restored=ref<string|null>(null), busy=ref(false), error=ref("");
async function run(task:()=>Promise<void>){
  if(busy.value||demo)return;
  busy.value=true;error.value="";
  try{await task();}catch(e){error.value=String(e);}finally{busy.value=false;}
}
async function pickSource(){await run(async()=>{const value=await chooseBackupSource();if(value!==null)source.value=value;});}
async function pickVault(){await run(async()=>{const value=await chooseBackupVault();if(value!==null)vault.value=value;});}
async function pickCapture(){await run(async()=>{const value=await chooseBackupCapture();if(value!==null){boundCapture.value="";capture.value=value;verified.value=null;restored.value=null;preview.value=null;missingReceipt.value=null;prepared.value=null;conflictReceipt.value=null;}});}
async function pickDestination(){await run(async()=>{const value=await chooseRestoreDestination();if(value!==null){destination.value=value;restored.value=null;}});}
async function createBackup(){await run(async()=>{const value=await createContentBackup();boundCapture.value="";verified.value=value;capture.value=value[1];restored.value=null;preview.value=null;missingReceipt.value=null;prepared.value=null;conflictReceipt.value=null;});}
async function verify(){await run(async()=>{verified.value=null;restored.value=null;preview.value=null;missingReceipt.value=null;prepared.value=null;conflictReceipt.value=null;verified.value=await verifyContentBackup();});}
async function restore(){await run(async()=>{restored.value=null;restored.value=await restoreContentBackup();});}
async function pickOriginal(){await run(async()=>{const value=await chooseOriginalTarget();if(value!==null){boundCapture.value="";original.value=value;preview.value=null;missingReceipt.value=null;prepared.value=null;conflictReceipt.value=null;}});}
async function previewOriginal(){await run(async()=>{resetReceipt.value=null;missingReceipt.value=null;prepared.value=null;conflictReceipt.value=null;preview.value=null;preview.value=await previewOriginalRestore();});}
async function applyMissing(){await run(async()=>{missingReceipt.value=null;prepared.value=null;conflictReceipt.value=null;preview.value=null;missingReceipt.value=await restoreMissing();});}
async function prepareConflicts(){await run(async()=>{preview.value=null;prepared.value=null;conflictReceipt.value=null;prepared.value=await prepareConflictRestore();});}
async function commitConflicts(){await run(async()=>{prepared.value=null;conflictReceipt.value=null;conflictReceipt.value=await commitConflictRestore();});}
</script>
<template>
  <header><h1>快照与还原 · 文件内容</h1></header>
  <p>显式选择目录，实际备份普通文件内容并验证 SHA-256。备份不等于资源归属，也不包含注册表还原、ACL、ADS、空目录或硬链接结构。</p>
  <p v-if="demo">演示模式不可执行实际备份、验证或还原。</p>
  <section v-if="registrationId">
    <h2>应用内容基线</h2>
    <p>应用：{{app?.name}} · {{app?.version||"未知版本"}}</p>
    <p>在软件安装后、首次运行前明确建立文件内容基线，才能日后恢复该时点；已有应用只能备份当前状态。基线不会被运行观察更新。</p>
    <header>
      <button :disabled="demo||busy" @click="run(refreshBaselines)">刷新基线</button>
      <button :disabled="busy" @click="emit('manage')">管理关联目录</button>
      <select v-model="rootId" :disabled="demo||busy">
        <option value="">请选择已关联的非共享目录</option>
        <option v-for="r in eligible" :key="r.root.id" :value="r.root.id">{{r.root.root_display}}</option>
      </select>
      <button class="blue" :disabled="demo||busy||!rootId" @click="captureBaseline">建立应用内容基线</button>
    </header>
    <p v-if="preferredRootId && !eligible.some(r=>r.root.id===preferredRootId)" class="warning">刚关联的目录不再可用于内容基线，请重新核对目录或共享状态，不自动选择其他目录。</p>
    <p v-if="!eligible.length">没有可选择的非共享关联目录。先关联确切的应用目录，未知数据不自动清理。</p>
    <p v-if="!baselines.length">暂无应用内容基线记录。</p>
    <div v-for="row in baselines" :key="row.capture_id">
      <p>{{new Date(row.captured_unix*1000).toLocaleString()}} · {{row.version||"未知版本"}} · {{row.files}} 个文件 · {{row.bytes}} 字节</p>
      <p>源：{{row.root_display}}<br/>备份库：{{row.vault_display}} · {{row.capture_id}}</p>
      <button :disabled="demo||busy" @click="selectBaseline(row)">验证并选择此基线还原</button>
    </div>
    <p v-if="boundCapture">已选择应用基线 {{boundCapture}}；下方已定位已验证备份和原位置，生成差分预览后逐步确认还原。不清理额外文件。</p>
  </section>
  <section v-if="!boundCapture">
    <h2>创建内容备份</h2>
    <p>源目录：{{ source || "尚未选择" }}</p>
    <p>备份库目录：{{ vault || "尚未选择，优先使用非系统盘" }}</p>
    <header>
      <button :disabled="demo||busy" @click="pickSource">选择备份源</button>
      <button :disabled="demo||busy" @click="pickVault">选择备份库</button>
      <button class="blue" :disabled="demo||busy||!source||!vault" @click="createBackup">创建内容备份</button>
    </header>
    <p>最多 20,000 个条目、4 GiB 文件内容。系统盘空间保留至少 10 GiB，不覆盖已有目录；创建前通过原生对话框确认。</p>
  </section>
  <section>
    <h2>完整性验证</h2>
    <p>备份目录：{{ capture || "尚未选择" }}</p>
    <header>
      <button :disabled="demo||busy||!!boundCapture" @click="pickCapture">选择已有备份</button>
      <button :disabled="demo||busy||!capture" @click="verify">验证备份</button>
    </header>
    <div v-if="verified">
      <p>已验证：{{ verified[0] }}</p>
      <p>{{ verified[2] }} 个文件 · {{ verified[3] }} 字节</p>
      <p>通过本次完整性复核，不代表文件所有权或自动允许恢复；还原时会再次校验。</p>
    </div>
  </section>
  <section>
    <h2>还原到新目录</h2>
    <p>还原目标根：{{ destination || "尚未选择" }}</p>
    <header>
      <button :disabled="demo||busy" @click="pickDestination">选择还原目标</button>
      <button class="blue" :disabled="demo||busy||!verified||!destination" @click="restore">还原到新目录</button>
    </header>
    <p>只创建独立的新目录，不修改原位置或覆盖文件。还原前原生确认，失败可能留下未完成新目录。</p>
    <p v-if="restored">还原成功：{{ restored }}</p>
  </section>
  <section>
    <h2>原位置还原预览（只读）</h2>
    <p>现有目标目录：{{ original || "尚未显式选择" }}</p>
    <header>
      <button :disabled="demo||busy||!!boundCapture" @click="pickOriginal">选择原位置目标</button>
      <button :disabled="demo||busy||!verified||!original" @click="previewOriginal">生成原位置预览</button>
    </header>
    <p>通过原生确认后只读校验和比较内容。缺失是候选，不表示可直接写入；冲突及额外文件默认保护。预览不会写文件；随后可选择只恢复缺失文件，绝不覆盖或删除现有文件。</p>
    <div v-if="preview">
      <p>一致 {{ preview[1] }} · 缺失候选 {{ preview[2] }} · 冲突 {{ preview[3] }} · 受保护额外 {{ preview[4] }}</p>
      <p>变化示例（最多100项，缺失候选优先展示）：</p>
      <ul><li v-for="([path,kind],index) in preview[5]" :key="index">{{ path }} — {{ dispositions[kind] }}</li></ul>
      <button v-if="boundCapture" class="blue" :disabled="demo||busy||!canReset" @click="resetKnownFiles">统一恢复基线文件</button>
      <p v-if="boundCapture">一次明确确认后处理受支持的缺失和同路径冲突，并重新校验。未知额外文件不动；路径别名、类型冲突或数量超限时，请分批或手动处理。</p>
      <button class="blue" :disabled="demo||busy||preview[2]===0||preview[2]>100" @click="applyMissing">只恢复缺失文件</button>
      <p>最多一次恢复100个已完整显示的缺失候选。执行前重新核验并原生确认；保留冲突与额外文件，目标下新增审计目录。此操作不是完整重置。</p>
      <h3>同路径内容冲突：{{ preview[6] ?? 0 }} 项可准备</h3>
      <ul><li v-for="path in (preview[7] ?? [])" :key="path">{{ path }}</li></ul>
      <button :disabled="demo||busy||!(preview[6]&&preview[6]<=20)" @click="prepareConflicts">备份并准备冲突替换</button>
      <p>最多20项精确路径上的内容冲突。准备阶段双份校验，不修改原件。其他冲突及额外文件继续保护。</p>
    </div>
  </section>
  <section v-if="prepared">
    <h2>冲突替换待确认</h2>
    <p>已准备 {{ prepared[0] }} 项，原件及备份版本已保存：{{ prepared[1] }}</p>
    <button class="blue" :disabled="demo||busy" @click="commitConflicts">确认执行冲突替换</button>
    <p>将重新验证现有文件，把原件移动到审计目录后放入备份版本；不是原子完整重置。保留其他冲突与额外文件。</p>
  </section>
  <section v-if="resetReceipt">
    <h2>{{resetReceipt.status==="verified"?"基线文件已核验恢复":"恢复未完全结束"}}</h2>
    <p>已确认恢复缺失 {{resetReceipt.restored_missing}} · 已确认替换冲突 {{resetReceipt.replaced_conflicts}} · 原预览受保护额外 {{resetReceipt.protected_extra}}。</p>
    <p v-if="resetReceipt.error" class="warning">{{resetReceipt.error}}。可能已有部分步骤完成；请保留审计并重新预览。</p>
    <p v-if="resetReceipt.missing_audit">缺失恢复审计位置：{{resetReceipt.missing_audit}}</p>
    <p v-if="resetReceipt.conflict_audit">冲突替换审计位置：{{resetReceipt.conflict_audit}}</p>
    <p>仅已绑定目录的普通文件内容，非软件全量出厂重置。</p>
  </section>
  <p v-if="conflictReceipt">已替换 {{ conflictReceipt[0] }} 个文件；原件及审计：{{ conflictReceipt[1] }}</p>
  <p v-if="missingReceipt">已恢复 {{ missingReceipt[0] }} 个缺失文件；审计目录：{{ missingReceipt[1] }}</p>
  <p v-if="busy">文件操作进行中，请稍候。</p>
  <p v-if="error" role="alert" class="warning">{{ error }}</p>
</template>
