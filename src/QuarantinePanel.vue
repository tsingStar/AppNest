<script setup lang="ts">
import {computed,ref,onMounted} from "vue";
import {demo,chooseQuarantineSource,chooseQuarantineVault,chooseQuarantineFiles,applyQuarantine,chooseUninstaller,launchUninstaller,pollUninstaller,chooseRegisteredUninstaller,checkUninstallerRegistration,openWindowsAppsSettings,type App,residualBaselines,residualPreview,residualApply,type ResidualPreview,type AppContentBaseline,type QuarantinePreview,type InstallerCandidate,type UninstallerStatus} from "./model";
const props=defineProps<{app?:App,auditId?:string}>();
const registrationId=computed(()=>props.app?.registration_id||"");
const registeredSelection=ref(false),registrationAbsent=ref<boolean|null>(null);
const successfulExit=computed(()=>typeof last.value?.[0].outcome==="object"&&"Exited" in last.value[0].outcome&&last.value[0].outcome.Exited.succeeded);
const matchingExited=computed(()=>!!registrationId.value&&last.value?.[0].registered_app?.registration_id===registrationId.value&&typeof last.value?.[0].outcome==="object"&&"Exited" in last.value[0].outcome);
async function detectExe(){await run(async()=>{
  uninstaller.value=null;registeredSelection.value=false;registrationAbsent.value=null;
  if(!registrationId.value)return;
  uninstaller.value=await chooseRegisteredUninstaller(registrationId.value);registeredSelection.value=true;
});}
async function checkRegistration(){await run(async()=>{
  registrationAbsent.value=null;
  if(!matchingExited.value||!last.value)return;
  registrationAbsent.value=await checkUninstallerRegistration(registrationId.value,last.value[0].operation_id);
});}
async function openSettings(){await run(async()=>{await openWindowsAppsSettings();});}
const residualOperation=ref(""),residualRows=ref<AppContentBaseline[]>([]),residualRoot=ref<ResidualPreview|null>(null),residualIndices=ref<number[]>([]),residualReceipt=ref<[number,string]|null>(null);
async function loadResiduals(operationId:string){await run(async()=>{
  residualOperation.value=operationId;residualRows.value=[];residualRoot.value=null;residualIndices.value=[];residualReceipt.value=null;
  residualRows.value=await residualBaselines(operationId);
});}
async function previewResidual(row:AppContentBaseline){await run(async()=>{
  residualRoot.value=null;residualIndices.value=[];residualReceipt.value=null;
  residualRoot.value=await residualPreview(residualOperation.value,row.capture_id);
});}
async function isolateResidual(){if(blocked.value||!residualRoot.value||!residualIndices.value.length)return;await run(async()=>{
  const indices=[...residualIndices.value];residualRoot.value=null;residualIndices.value=[];residualReceipt.value=null;
  residualReceipt.value=await residualApply(indices);
});}
const source=ref<string|null>(null),vault=ref<string|null>(null),preview=ref<QuarantinePreview|null>(null);
const receipt=ref<[number,string]|null>(null),busy=ref(false),error=ref("");
const uninstaller=ref<InstallerCandidate|null>(null),last=ref<UninstallerStatus|null>(null),refreshRequired=ref(!demo);
const blocked=computed(()=>refreshRequired.value||last.value?.[1]===true);
const ready=computed(()=>preview.value!==null&&preview.value[0]>=1&&preview.value[0]<=100&&preview.value[2].length===preview.value[0]);
async function run(task:()=>Promise<void>){
  if(demo||busy.value)return;
  busy.value=true;error.value="";
  try{await task();}catch(e){error.value=String(e);}finally{busy.value=false;}
}
async function pickSource(){await run(async()=>{const chosen=await chooseQuarantineSource();if(chosen!==null){source.value=chosen;preview.value=null;receipt.value=null;}});}
async function pickVault(){await run(async()=>{const chosen=await chooseQuarantineVault();if(chosen!==null){vault.value=chosen;preview.value=null;receipt.value=null;}});}
async function pickFiles(){await run(async()=>{preview.value=null;receipt.value=null;preview.value=await chooseQuarantineFiles();});}
async function apply(){if(!ready.value||blocked.value)return;await run(async()=>{preview.value=null;receipt.value=null;receipt.value=await applyQuarantine();});}
async function chooseExe(){await run(async()=>{registeredSelection.value=false;registrationAbsent.value=null;uninstaller.value=null;uninstaller.value=await chooseUninstaller();});}
async function launchExe(){
  if(blocked.value||!uninstaller.value)return;
  await run(async()=>{
    preview.value=null;receipt.value=null;
    refreshRequired.value=true;registrationAbsent.value=null;
    last.value=await launchUninstaller();
    uninstaller.value=null;registeredSelection.value=false;
    refreshRequired.value=false;
  });
}
async function refreshExe(){
  await run(async()=>{registrationAbsent.value=null;last.value=await pollUninstaller();refreshRequired.value=false;if(last.value?.[1])preview.value=null;});
}
const observedOutcome=computed(()=>last.value?.[0].outcome);
const outcomeText=computed(()=>{
  const o=observedOutcome.value;
  if(!o)return "尚无启动记录";
  if(o==="Prepared")return "已准备，启动结果未确认";
  if("Running" in o)return "父进程 PID "+o.Running.pid+" · "+(last.value?.[1]?"本次正在追踪":"历史记录，未重新连接进程");
  if("Exited" in o){if(last.value?.[0].registered_app?.msi_product_code&&o.Exited.exit_code===3010)return "MSI 需要重启后完成（3010），暂不允许关联残留清理";return "父进程已退出 · 退出码 "+(o.Exited.exit_code??"未知");}
  return "启动失败："+o.LaunchFailed.reason;
});
onMounted(async()=>{if(!demo){await refreshExe();if(props.auditId)await loadResiduals(props.auditId);}});
</script>
<template>
  <header><h1>卸载与回收站 · 安全隔离</h1></header>
  <p>可以明确选择软件自带的官方卸载器；请关闭相关程序并提前备份。AppNest 不推断共享数据的所有权，只隔离您逐个明确选中的普通文件。</p>
  <p v-if="demo">演示模式不可执行真实文件操作。</p>
  <section>
    <h2>启动官方卸载器</h2>
    <p>支持识别当前应用安装目录内的独立登记 EXE、正规 MSI 产品或手动选择可信 EXE；不执行任意登记命令、不自动提权、不验证发行者。卸载器自身可能删除数据；请确认已备份。</p>
    <p v-if="registrationId">当前应用：{{app?.name}} · {{app?.version||"未知版本"}}。登记含不受支持的参数、MSI 产品身份/上下文无法确认、来源不一致或路径不受支持时，使用系统卸载；AppNest 不会猜测执行命令。</p>
    <header>
      <button v-if="registrationId" :disabled="demo||busy||blocked" @click="detectExe">识别登记卸载器</button>
      <button :disabled="demo||busy||blocked" @click="openSettings">打开 Windows 已安装应用</button>
      <button :disabled="demo||busy||blocked" @click="chooseExe">选择卸载器 EXE</button>
      <button class="blue" :disabled="demo||busy||blocked||!uninstaller" @click="launchExe">确认启动卸载器</button>
      <button :disabled="demo||busy" @click="refreshExe">刷新卸载器状态</button>
    </header>
    <div v-if="uninstaller">
      <p v-if="registeredSelection">来自当前应用登记，经指纹核验；请独立确认来源。</p>
      <p v-if="uninstaller[3]">Windows Installer 产品：{{uninstaller[3]}} · 使用系统 MSI 卸载，不静默、不自动请求重启。</p>
      <p>已选：{{uninstaller[0]}} · {{uninstaller[1]}} 字节</p>
      <p>SHA256：{{uninstaller[2]}}</p>
    </div>
    <p>{{outcomeText}}</p>
    <p v-if="last">审计：{{last[0].operation_id}}<span v-if="last[0].registered_app"> · 应用：{{last[0].registered_app.app_name}} {{last[0].registered_app.version}}</span></p>
    <button v-if="matchingExited" :disabled="demo||busy||blocked" @click="checkRegistration">检查原卸载登记</button>
    <button v-if="matchingExited && successfulExit && registrationAbsent===true" :disabled="demo||busy||blocked" @click="last && loadResiduals(last[0].operation_id)">查看关联残留基线</button>
    <p v-if="registrationAbsent===true">原登记键已全部不存在（MSI 同时检查产品状态），仅是卸载线索；不代表软件、子进程或数据均已清除。</p>
    <p v-else-if="registrationAbsent===false">仍发现原登记键，暂不能确认卸载状态。</p>
    <p v-if="refreshRequired">请先刷新状态；确认父进程是否已退出或启动操作已取消。</p>
    <p>只记录直接启动的父进程。退出码 0 不证明软件或子进程全部卸载完成，AppNest 不自动清理任何文件。</p>
  </section>
  <section v-if="residualOperation">
    <h2>应用关联残留 · 历史审计</h2>
    <p>卸载启动审计：{{residualOperation}}。只列出身份及时间相符的卸载前基线。原登记缺失不代表归属或完整卸载；未知、变更和共享数据始终保护。</p>
    <button :disabled="demo||busy" @click="loadResiduals(residualOperation)">刷新可用基线</button>
    <p v-if="!residualRows.length">没有符合条件的卸载前内容基线；仍可手动核对并选择普通残留文件。</p>
    <div v-for="row in residualRows" :key="row.capture_id">
      <p>{{row.app_name}} {{row.version}} · {{new Date(row.captured_unix*1000).toLocaleString()}}<br/>{{row.root_display}}</p>
      <button :disabled="demo||busy||blocked" @click="previewResidual(row)">核验并预览关联残留</button>
    </div>
    <div v-if="residualRoot">
      <p>与基线一致 {{residualRoot.matching_total}} · 已缺失 {{residualRoot.missing}} · 保护差异 {{residualRoot.protected_changes}} · 未预览 {{residualRoot.not_previewed}}</p>
      <p>逐项确认以下普通文件为可隔离的残留；无默认勾选。未选及未知文件不会移动。</p>
      <p v-if="!residualRoot.candidates.length">没有可隔离候选。</p>
      <label v-for="([path,bytes],i) in residualRoot.candidates" :key="i" style="display:block;">
        <input type="checkbox" v-model="residualIndices" :value="i" :disabled="busy||blocked" /> {{path}} · {{bytes}} 字节
      </label>
      <button class="blue" :disabled="demo||busy||blocked||!residualIndices.length" @click="isolateResidual">确认隔离所选应用残留</button>
      <p>选择独立同卷回收库并原生确认实际文件清单后才移动；保留可验证恢复数据和应用历史凭证，不永久删除、不释放同卷空间。</p>
    </div>
    <p v-if="residualReceipt">已隔离 {{residualReceipt[0]}} 个明确选择的文件。可验证还原 payload：{{residualReceipt[1]}}</p>
  </section>
  <section>
    <h2>选择范围</h2>
    <p>残留文件所在根：{{source||"尚未选择"}}</p>
    <p>回收库：{{vault||"尚未选择同卷独立目录"}}</p>
    <header>
      <button :disabled="demo||busy" @click="pickSource">选择残留文件根</button>
      <button :disabled="demo||busy" @click="pickVault">选择回收库</button>
      <button :disabled="demo||busy||blocked||!source||!vault" @click="pickFiles">逐个选择文件并预览</button>
    </header>
    <p>最多100个文件、4 GiB，拒绝链接、越界和变化后的文件。未选文件与未知资源不会移动。只读预览不修改数据。</p>
  </section>
  <section v-if="preview">
    <h2>选中文件清单</h2>
    <p>已选 {{preview[0]}} 个文件 · {{preview[1]}} 字节</p>
    <ul><li v-for="([path,bytes],i) in preview[2]" :key="i">{{path}} — {{bytes}} 字节</li></ul>
    <button class="blue" :disabled="demo||busy||blocked||!ready" @click="apply">确认移入回收站</button>
    <p>再次原生确认并重新校验后才移动。不会永久删除、覆盖，也不会立即释放同一磁盘空间。失败可能保留部分移动和审计记录；取消后需要重新预览。</p>
  </section>
  <section v-if="receipt">
    <h2>回收操作完成</h2>
    <p>已隔离 {{receipt[0]}} 个文件。</p>
    <p>完整备份目录：{{receipt[1]}}</p>
    <p>在“快照与还原”选择上述 payload 目录，验证后可还原至新目录或只恢复原地址的缺失文件。</p>
  </section>
  <p v-if="busy">文件操作进行中，请稍候。</p>
  <p v-if="error" role="alert" class="warning">{{error}}</p>
</template>