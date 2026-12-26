<script setup lang="ts">
import {computed,onMounted,ref,watch} from "vue";
import {demo,managedList,attachManagedRoot,scanManagedRoot,scanManagedMigratedRoot,suggestManagedRoots,attachManagedSuggestion,type RootSuggestion,type App,type ManagedObservation} from "./model";
const props=defineProps<{apps:App[],initialRegistrationId?:string|null}>();
const selected=ref(props.initialRegistrationId||"");
const eligible=computed(()=>props.apps.filter(a=>!!a.registration_id));
const rows=ref<ManagedObservation[]>([]),busy=ref(false),error=ref(""),notice=ref("");
const suggestions=ref<RootSuggestion[]>([]),suggested=ref(false);
watch(selected,()=>{suggestions.value=[];suggested.value=false;});
const changeLabels={Created:"新增",MetadataChanged:"元数据变化",Missing:"缺失（保护）"};
async function run(task:()=>Promise<void>){
  if(demo||busy.value)return;busy.value=true;error.value="";notice.value="";
  try{await task();}catch(e){error.value=String(e);}finally{busy.value=false;}
}
async function refresh(){await run(async()=>{rows.value=await managedList();});}
async function attach(){await run(async()=>{
  const attached=await attachManagedRoot(selected.value);
  if(attached){rows.value=await managedList();notice.value="关联完成，尚未扫描；可建立初次观察基线。";}
});}
async function scan(row:ManagedObservation){await run(async()=>{
  const current=await scanManagedRoot(row.root.id);
  rows.value=rows.value.map(r=>r.root.id===current.root.id?current:r);
  notice.value="只读观察完成，文件保持不变。";
});}
async function suggest(){await run(async()=>{suggestions.value=[];suggested.value=false;suggestions.value=await suggestManagedRoots(selected.value);suggested.value=true;});}
async function attachHint(index:number){await run(async()=>{const attached=await attachManagedSuggestion(selected.value,index);if(attached){rows.value=await managedList();notice.value="已确认关联建议目录。";}});}
async function scanMigrated(row:ManagedObservation){await run(async()=>{
  const current=await scanManagedMigratedRoot(row.root.id);
  rows.value=rows.value.map(r=>r.root.id===current.root.id?current:r);
  notice.value="已观察明确核验的迁移目标，原基线路径不变。";
});}
onMounted(()=>{if(!demo)void refresh();});
</script>
<template>
  <header>
    <h1>资源追踪 · 应用关联</h1>
    <button :disabled="demo||busy" @click="refresh">刷新关联</button>
  </header>
  <p>按应用登记关联您明确选择的专属或共享数据目录，记录首次观察及运行后的变化。关联是管理线索，不是独占归属证明，不会自动删除文件。</p>
  <p v-if="demo">演示模式不打开本机目录，不建立实际关联。</p>
  <section>
    <h2>添加关联目录</h2>
    <label>选择应用　
      <select v-model="selected" :disabled="demo||busy">
        <option value="">请选择已登记应用</option>
        <option v-for="app in eligible" :key="app.registration_id!" :value="app.registration_id">{{app.name}} {{app.version||""}} {{app.publisher||""}}</option>
      </select>
    </label>
    <button class="blue" :disabled="demo||busy||!selected" @click="attach">选择并关联目录</button>
    <button :disabled="demo||busy||!selected" @click="suggest">查找可能的关联目录</button>
    <p>建议只检查登记安装位置、LocalAppData、AppData 和 ProgramData 中有限名称匹配的目录是否存在，不读取内容或遍历整个磁盘。</p>
    <p v-if="suggested&&!suggestions.length">未发现符合的候选，请手动选择目录。</p>
    <ul v-if="suggestions.length"><li v-for="(hint,index) in suggestions" :key="hint.path_display"><p>{{hint.path_display}} · {{hint.reason}}</p><button :disabled="demo||busy" @click="attachHint(index)">关联此建议目录</button></li></ul>
    <p>最多每应用10个、总50个目录。明确原生确认后仅存绑定；同应用重叠路径拒绝，跨应用重叠显示共享线索并默认保护。</p>
  </section>
  <p v-if="!rows.length">尚无关联目录。可从上方选择已登记应用并添加目录。</p>
  <section v-for="row in rows" :key="row.root.id">
    <header>
      <h2>{{row.root.app_name}}</h2>
      <button :disabled="demo||busy" @click="scan(row)">{{row.scans?"观察运行变化":"建立观察基线"}}</button>
      <button :disabled="demo||busy" @click="scanMigrated(row)">观察已迁移目录</button>
    </header>
    <p>{{row.root.root_display}}</p>
    <p v-if="row.actual_root">最近核验的实际目标：{{row.actual_root}}</p>
    <p><mark>{{row.root.shared?"跨应用目录重叠 · 默认保护":"已关联 · 归属未知"}}</mark></p>
    <p v-if="row.scans===0">尚未进行只读观察。</p>
    <div v-else>
      <p>观察 {{row.scans}} 次 · 当前 {{row.files}} 个文件 · {{row.bytes}} 字节</p>
      <p>最近观察：{{new Date((row.last_unix||0)*1000).toLocaleString()}}</p>
      <p>相对基线：新增 {{row.baseline.created}} · 变化 {{row.baseline.changed}} · 缺失 {{row.baseline.missing}}</p>
      <p>相对上次：新增 {{row.previous.created}} · 变化 {{row.previous.changed}} · 缺失 {{row.previous.missing}}</p>
      <ul><li v-for="([path,kind],i) in row.examples" :key="i">{{path}} — {{changeLabels[kind]}}</li></ul>
      <p>仅比较路径、大小、修改时间，不证明进程因果或内容一致。基线和最近观察保留在本地；例子最多20条。</p>
    </div>
  </section>
  <p v-if="busy">正在执行关联或只读观察，请稍候。</p>
  <p v-if="notice">{{notice}}</p>
  <p v-if="error" class="warning" role="alert">{{error}}</p>
</template>