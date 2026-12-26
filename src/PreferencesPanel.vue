<script setup lang="ts">
import {onMounted,ref} from "vue";
import {demo,readAppPreferences,type AppPreferences} from "./model";
const info=ref<AppPreferences|null>(null),busy=ref(false),error=ref("");
async function refresh(){if(demo||busy.value)return;busy.value=true;error.value="";
try{info.value=await readAppPreferences();}catch(e){error.value=String(e);}finally{busy.value=false;}}
onMounted(()=>{if(!demo)void refresh();});
</script>
<template>
 <header><h1>偏好设置 · 安全与存储</h1><button :disabled="demo||busy" @click="refresh">刷新信息</button></header>
 <section>
  <h2>AppNest</h2>
  <p>Windows 11 x64 安全应用资源管理器 · {{info?.[0]||"0.1 内测版"}}</p>
  <p>普通用户权限 · 显式确认 · 未知或共享数据默认保护。</p>
 </section>
 <section>
  <h2>本地数据位置</h2>
  <p v-if="demo">演示模式不读取本机路径。</p>
  <div v-if="info"><p>数据/缓存目录：{{info[1]}}</p><p>SQLite：{{info[2]}}</p><p>{{info[3]?"已使用明确的专用目录覆盖":"使用系统默认应用数据位置"}}</p></div>
  <p>如需节省系统盘空间，可在非系统 NTFS 卷创建一个专用空目录，在当前启动环境设置 APPNEST_DATA_DIR 为该目录后重启 AppNest。</p>
  <p><code>$env:APPNEST_DATA_DIR='D:\AppNestData'</code></p>
  <p>必须是全新空目录或此前由 AppNest 初始化的专用目录。之前的数据库不会被自动移动或删除；重新启动后路径才生效。</p>
 </section>
 <section>
  <h2>安全策略</h2>
  <p>系统盘备份/恢复保留至少 10 GiB 可用空间；普通文件内容操作最多 20,000 条目和 4 GiB，明确选择回收文件最多100项，精确冲突最多20项。</p>
  <p>备份库和迁移目标优先非系统盘。安装/卸载仅直接执行明确选择的 EXE；关联建议、元数据观察和启动结果均不能证明独占归属。</p>
  <p>本版本不是强制沙箱，禁止把普通文件备份当作任意程序的完整系统状态。</p>
 </section>
 <p v-if="busy">读取设置中，请稍候。</p>
 <p v-if="error" class="warning" role="alert">{{error}}</p>
</template>