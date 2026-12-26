<script setup lang="ts">
import {onMounted,ref} from "vue";
import {demo,readAuditOverview,inspectAuditFolder,type AuditOverview,type AuditFolderHint,type InstallerLaunchAudit} from "./model";
const emit=defineEmits<{residual:[operationId:string]}>();
function canResidual(a:InstallerLaunchAudit){return !!a.registered_app&&typeof a.outcome==="object"&&"Exited" in a.outcome&&a.outcome.Exited.succeeded;}
const history=ref<AuditOverview>([[],[],[]]),folder=ref<AuditFolderHint|null>(null),busy=ref(false),error=ref("");
async function run(task:()=>Promise<void>){if(demo||busy.value)return;busy.value=true;error.value="";try{await task();}catch(e){error.value=String(e);}finally{busy.value=false;}}
async function refresh(){await run(async()=>{history.value=await readAuditOverview();});}
async function inspect(){await run(async()=>{const result=await inspectAuditFolder();if(result)folder.value=result;});}
function when(at:number){return new Date(at*1000).toLocaleString();}
function launch(a:InstallerLaunchAudit){
  const o=a.outcome;
  if(o==="Prepared")return "已准备（启动结果未确认）";
  if("Running" in o)return "最后记录：PID "+o.Running.pid+"（不等于实时状态）";
  if("Exited" in o){if(a.registered_app?.msi_product_code&&o.Exited.exit_code===3010)return "MSI 需要重启后完成（3010）";return "父进程退出码："+(o.Exited.exit_code??"未知");}
  return "启动失败："+o.LaunchFailed.reason;
}
const states={pending:"待完成",completed:"已结束观察",failed:"失败",cancelled:"已取消"};
onMounted(()=>{if(!demo)void refresh();});
</script>
<template>
 <header><h1>操作日志</h1><button :disabled="demo||busy" @click="refresh">刷新历史</button></header>
 <p>从本地 SQLite 读取最近100条安装观察、安装器与卸载器启动审计。历史状态不代表当前进程状态，不证明安装或卸载完成。</p>
 <p v-if="demo">演示模式不读取本机审计记录。</p>
 <section>
  <h2>安装观察</h2>
  <p v-if="!history[0].length">暂无记录</p>
  <p v-for="item in history[0]" :key="item.operation_id"><b>{{states[item.status]}}</b> · {{when(item.started_unix)}} · {{item.root_display}}<br/>新增 {{item.created}} · 变化 {{item.metadata_changed}} · 缺失 {{item.missing}}<br/>{{item.operation_id}} {{item.reason||""}}</p>
 </section>
 <section>
  <h2>安装器 / 卸载器启动审计</h2>
  <p v-if="!history[1].length&&!history[2].length">暂无记录</p>
  <p v-for="a in history[1]" :key="'install-'+a.operation_id">安装 · {{when(a.requested_unix)}} · {{a.installer_display}}<br/>{{launch(a)}}<br/>{{a.operation_id}}</p>
  <p v-for="a in history[2]" :key="'uninstall-'+a.operation_id">卸载 · {{when(a.requested_unix)}} · {{a.installer_display}}<span v-if="a.registered_app"><br/>应用：{{a.registered_app.app_name}} {{a.registered_app.version}}<span v-if="a.registered_app.msi_product_code"> · MSI {{a.registered_app.msi_product_code}}</span></span><br/>{{launch(a)}}<br/>{{a.operation_id}}<br/><button v-if="canResidual(a)" :disabled="demo||busy" @click="emit('residual',a.operation_id)">查看应用残留</button></p>
 </section>
 <section>
  <h2>文件操作审计目录</h2>
  <p>备份、回收、恢复、迁移及释放旧副本各自保留文件凭证。明确选择对应审计目录，可以查看固定名称凭证的存在性；不扫描其中的用户数据，也不使用记录的路径。</p>
  <button :disabled="demo||busy" @click="inspect">选择审计目录</button>
  <div v-if="folder">
   <p>目录：{{folder.root_display}}</p>
   <p v-if="!folder.receipts.length">未发现已知凭证文件。</p>
   <ul><li v-for="row in folder.receipts" :key="row.name">{{row.name}} · {{row.protected?"非普通文件（保护）":row.bytes+" 字节"}}</li></ul>
   <p>文件存在不是完整性或可信度证明；通过相关功能再次核验才能操作。</p>
  </div>
 </section>
 <p v-if="busy">读取审计中，请稍候。</p>
 <p v-if="error" class="warning" role="alert">{{error}}</p>
</template>