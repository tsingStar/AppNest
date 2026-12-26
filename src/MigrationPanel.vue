<script setup lang="ts">
import {ref} from "vue";
import {demo,chooseMigrationSource,chooseMigrationDestination,previewMigration,prepareMigration,commitMigration,
  chooseMigrationReturnAudit,chooseMigrationReturnParent,previewMigrationReturn,prepareMigrationReturn,commitMigrationReturn,
  previewOldRelease,prepareOldRelease,commitOldRelease,type ReleasePrepared,type ReleaseReceipt,type MigrationPreview,type MigrationPrepared,type MigrationCommitted} from "./model";
const source=ref<string|null>(null),destination=ref<string|null>(null);
const returnAudit=ref<string|null>(null),returnParent=ref<string|null>(null);
const preview=ref<MigrationPreview|null>(null),prepared=ref<MigrationPrepared|null>(null),receipt=ref<MigrationCommitted|null>(null);
const backPreview=ref<MigrationPreview|null>(null),backPrepared=ref<MigrationPrepared|null>(null),backReceipt=ref<[string,string]|null>(null);
const releasePreview=ref<MigrationPreview|null>(null),releasePrepared=ref<ReleasePrepared|null>(null),releaseReceipt=ref<ReleaseReceipt|null>(null);
const busy=ref(false),error=ref("");
async function run(task:()=>Promise<void>){
  if(demo||busy.value)return;busy.value=true;error.value="";
  try{await task();}catch(e){error.value=String(e);}finally{busy.value=false;}
}
function resetMigration(){preview.value=null;prepared.value=null;receipt.value=null;}
function resetRelease(){releasePreview.value=null;releasePrepared.value=null;releaseReceipt.value=null;}
function resetReturn(){backPreview.value=null;backPrepared.value=null;backReceipt.value=null;resetRelease();}
async function pickSource(){await run(async()=>{const v=await chooseMigrationSource();if(v!==null){source.value=v;resetMigration();}});}
async function pickDestination(){await run(async()=>{const v=await chooseMigrationDestination();if(v!==null){destination.value=v;resetMigration();}});}
async function inspect(){await run(async()=>{resetMigration();preview.value=await previewMigration();});}
async function prepare(){await run(async()=>{preview.value=null;prepared.value=null;prepared.value=await prepareMigration();});}
async function commit(){await run(async()=>{prepared.value=null;receipt.value=await commitMigration();});}
async function pickReturnAudit(){await run(async()=>{const v=await chooseMigrationReturnAudit();if(v!==null){returnAudit.value=v;resetReturn();}});}
async function pickReturnParent(){await run(async()=>{const v=await chooseMigrationReturnParent();if(v!==null){returnParent.value=v;resetReturn();}});}
async function inspectReturn(){await run(async()=>{resetReturn();backPreview.value=await previewMigrationReturn();});}
async function prepareReturn(){await run(async()=>{backPreview.value=null;backPrepared.value=null;backPrepared.value=await prepareMigrationReturn();});}
async function commitReturn(){await run(async()=>{backPrepared.value=null;backReceipt.value=await commitMigrationReturn();});}
async function inspectRelease(){await run(async()=>{resetReturn();releasePreview.value=await previewOldRelease();});}
async function archiveRelease(){await run(async()=>{releasePreview.value=null;releasePrepared.value=null;releasePrepared.value=await prepareOldRelease();});}
async function applyRelease(){await run(async()=>{releasePrepared.value=null;releaseReceipt.value=await commitOldRelease();});}
</script>
<template>
  <header><h1>数据迁移 · NTFS Junction</h1></header>
  <p>迁移专属应用数据到另一目录，并保持原路径访问。仅处理明确选择的普通本地 NTFS 数据目录；不推断数据所有权。请先关闭相关应用。</p>
  <p v-if="demo">演示模式不能操作真实目录、迁移或迁回。</p>
  <section>
    <h2>1. 选择迁移范围</h2>
    <p>原数据目录：{{source||"尚未选择"}}</p>
    <p>目标库：{{destination||"尚未选择独立 NTFS 目录"}}</p>
    <header>
      <button :disabled="demo||busy" @click="pickSource">选择原数据目录</button>
      <button :disabled="demo||busy" @click="pickDestination">选择迁移目标库</button>
      <button :disabled="demo||busy||!source||!destination" @click="inspect">生成迁移预览</button>
    </header>
    <p>最多 20,000 个条目、4 GiB。拒绝系统/宽泛目录、命名流、硬链接、重解析点和不支持的属性，保留内容、空目录、普通权限及修改时间。不保留 SACL、创建或访问时间。</p>
  </section>
  <section v-if="preview">
    <h2>2. 只读预览</h2>
    <p>{{preview[2]}} 个文件 · {{preview[3]}} 个目录 · {{preview[4]}} 字节</p>
    <p>{{preview[0]}} → {{preview[1]}}</p>
    <p>文件示例（最多20项）：</p>
    <ul><li v-for="path in preview[5]" :key="path">{{path}}</li></ul>
    <button class="blue" :disabled="demo||busy" @click="prepare">准备已校验副本</button>
    <p>需原生确认。复制并验证内容及权限，新目标库空间不足时拒绝，原数据不动。</p>
  </section>
  <section v-if="prepared">
    <h2>3. 迁移切换待确认</h2>
    <p>已校验 {{prepared[4]}} 个文件。</p>
    <p>原路径：{{prepared[0]}}</p><p>目标：{{prepared[1]}}</p><p>将保留原件于：{{prepared[2]}}</p><p>审计目录：{{prepared[3]}}</p>
    <button class="blue" :disabled="demo||busy" @click="commit">确认切换原路径</button>
    <p>再次原生确认后先保留原件再建立链接。失败尽可能无覆盖回退，不会自动永久删除或释放旧卷空间。</p>
  </section>
  <section v-if="receipt">
    <h2>迁移完成</h2>
    <p>原路径：{{receipt[0]}}</p><p>实际数据：{{receipt[1]}}</p><p>保留原件：{{receipt[2]}}</p><p>迁移审计：{{receipt[3]}}</p>
    <p>请先确认应用运行正常。保存迁移审计目录用于之后迁回；默认保留旧原件。如需释放原盘空间，请先独立归档旧原件并再确认。</p>
  </section>
  <section>
    <h2>迁回 · 保留最新运行数据</h2>
    <p>迁移审计：{{returnAudit||"尚未选择"}}</p><p>原链接的物理父目录：{{returnParent||"尚未选择"}}</p>
    <header>
      <button :disabled="demo||busy" @click="pickReturnAudit">选择迁移审计目录</button>
      <button :disabled="demo||busy" @click="pickReturnParent">选择原链接父目录</button>
      <button :disabled="demo||busy||!returnAudit||!returnParent" @click="inspectReturn">生成迁回预览</button>
    </header>
    <p>通过明确选择的父目录和完成记录核对原链接的精确子名称及目标，不使用历史路径自动操作。读取迁移后当前数据。</p>
  </section>
  <section v-if="backPreview">
    <h2>迁回只读预览</h2>
    <p>{{backPreview[2]}} 个文件 · {{backPreview[3]}} 个目录 · {{backPreview[4]}} 字节</p>
    <p>{{backPreview[0]}} → {{backPreview[1]}}</p>
    <ul><li v-for="path in backPreview[5]" :key="path">{{path}}</li></ul>
    <button class="blue" :disabled="demo||busy" @click="prepareReturn">准备迁回副本</button>
    <p>从当前实时目录复制到原卷的全新暂存目录，保留新的文件与修改。原卷空间不足则拒绝。</p>
  </section>
  <section v-if="backPrepared">
    <h2>迁回切换待确认</h2>
    <p>已校验 {{backPrepared[4]}} 个文件。</p>
    <p>原物理路径：{{backPrepared[0]}}</p><p>实时目标：{{backPrepared[1]}}</p><p>归档链接：{{backPrepared[2]}}</p><p>审计：{{backPrepared[3]}}</p>
    <button class="blue" :disabled="demo||busy" @click="commitReturn">确认迁回原目录</button>
    <p>再次原生确认；把核准的旧链接归档并切换为真实目录，保留实时目标与旧原件。</p>
  </section>
  <section v-if="backReceipt">
    <h2>迁回完成</h2><p>物理目录：{{backReceipt[0]}}</p><p>审计：{{backReceipt[1]}}</p>
  </section>
  <section>
    <h2>释放原盘空间 · 可选</h2>
    <p>先明确选择上方的迁移审计和原链接物理父目录。仅对完整迁移后保留的初始旧副本处理，必须归档到不同 NTFS 卷，实时数据、原链接及未知文件不动。</p>
    <button :disabled="demo||busy||!returnAudit||!returnParent" @click="inspectRelease">预览旧副本空间释放</button>
  </section>
  <section v-if="releasePreview">
    <h2>旧副本只读预览</h2>
    <p>旧副本：{{releasePreview[0]}}</p><p>归档库：{{releasePreview[1]}}</p>
    <p>{{releasePreview[2]}} 个文件 · {{releasePreview[3]}} 个目录 · {{releasePreview[4]}} 逻辑字节</p>
    <button :disabled="demo||busy" @click="archiveRelease">准备独立校验归档</button>
    <p>归档验证成功之前不删除任何旧件。不会用已产生新数据的实时目标代替初始旧副本。</p>
  </section>
  <section v-if="releasePrepared">
    <h2>旧副本释放待确认</h2>
    <p>只释放：{{releasePrepared[0]}}</p><p>保留归档：{{releasePrepared[1]}}</p><p>审计：{{releasePrepared[2]}}</p>
    <p>{{releasePrepared[3]}} 个文件 · {{releasePrepared[4]}} 逻辑字节</p>
    <p class="warning">此操作会删除原卷的已验证旧文件。另一卷完整归档保留，原链接、实时目标和旧副本根仍保留。失败记录部分操作，不移除未知或变化的文件。</p>
    <button :disabled="demo||busy" @click="applyRelease">确认释放已归档旧副本</button>
  </section>
  <section v-if="releaseReceipt">
    <h2>旧副本释放完成</h2><p>已释放 {{releaseReceipt[0]}} 个文件 · {{releaseReceipt[1]}} 逻辑字节</p>
    <p>归档：{{releaseReceipt[2]}}</p><p>审计：{{releaseReceipt[3]}}</p>
    <p>逻辑字节并非实际卷可用空间的精确增量。仍可从实时目标迁回最新数据。</p>
  </section>
  <p v-if="busy">目录操作中，请稍候。</p>
  <p v-if="error" role="alert" class="warning">{{error}}</p>
</template>