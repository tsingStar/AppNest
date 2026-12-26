<script setup lang="ts">
import {computed,ref} from "vue";
import {demo,chooseQuarantineSource,chooseQuarantineVault,chooseQuarantineFiles,applyQuarantine,type QuarantinePreview} from "./model";
const source=ref<string|null>(null),vault=ref<string|null>(null),preview=ref<QuarantinePreview|null>(null);
const receipt=ref<[number,string]|null>(null),busy=ref(false),error=ref("");
const ready=computed(()=>preview.value!==null&&preview.value[0]>=1&&preview.value[0]<=100&&preview.value[2].length===preview.value[0]);
async function run(task:()=>Promise<void>){
  if(demo||busy.value)return;
  busy.value=true;error.value="";
  try{await task();}catch(e){error.value=String(e);}finally{busy.value=false;}
}
async function pickSource(){await run(async()=>{const chosen=await chooseQuarantineSource();if(chosen!==null){source.value=chosen;preview.value=null;receipt.value=null;}});}
async function pickVault(){await run(async()=>{const chosen=await chooseQuarantineVault();if(chosen!==null){vault.value=chosen;preview.value=null;receipt.value=null;}});}
async function pickFiles(){await run(async()=>{preview.value=null;receipt.value=null;preview.value=await chooseQuarantineFiles();});}
async function apply(){if(!ready.value)return;await run(async()=>{preview.value=null;receipt.value=null;receipt.value=await applyQuarantine();});}
</script>
<template>
  <header><h1>卸载与回收站 · 安全隔离</h1></header>
  <p>请先通过软件自身的官方卸载流程卸载并关闭相关程序。AppNest 不推断共享数据的所有权，只隔离您逐个明确选中的普通文件。</p>
  <p v-if="demo">演示模式不可执行真实文件操作。</p>
  <section>
    <h2>选择范围</h2>
    <p>残留文件所在根：{{source||"尚未选择"}}</p>
    <p>回收库：{{vault||"尚未选择同卷独立目录"}}</p>
    <header>
      <button :disabled="demo||busy" @click="pickSource">选择残留文件根</button>
      <button :disabled="demo||busy" @click="pickVault">选择回收库</button>
      <button :disabled="demo||busy||!source||!vault" @click="pickFiles">逐个选择文件并预览</button>
    </header>
    <p>最多100个文件、4 GiB，拒绝链接、越界和变化后的文件。未选文件与未知资源不会移动。只读预览不修改数据。</p>
  </section>
  <section v-if="preview">
    <h2>选中文件清单</h2>
    <p>已选 {{preview[0]}} 个文件 · {{preview[1]}} 字节</p>
    <ul><li v-for="([path,bytes],i) in preview[2]" :key="i">{{path}} — {{bytes}} 字节</li></ul>
    <button class="blue" :disabled="demo||busy||!ready" @click="apply">确认移入回收站</button>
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