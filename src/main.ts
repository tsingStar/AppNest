import { createApp } from "vue";
import {invoke} from "@tauri-apps/api/core";
import {uiSelfCheck} from "./model";
import App from "./App.vue";
import "./style.css";
createApp(App).mount("#app");

// Smoke executable only registers this IPC, and has demo mode forced before
// scripts run. Normal application builds never call the readiness command.
if (uiSelfCheck) {
  const started=Date.now();
  let stage=0;
  const button=(label:string)=>Array.from(document.querySelectorAll<HTMLButtonElement>("main button")).find(b=>b.innerText.trim()===label);
  const timer=window.setInterval(()=>{
    const body=document.body.innerText;
    const advance=(b:HTMLButtonElement|undefined)=>{
      if(!b||b.disabled)return;
      b.click();stage++;
    };
    if(body.includes("演示数据")){
      if(stage===0)advance(document.querySelector<HTMLButtonElement>("button.row")??undefined);
      else if(stage===1)advance(button("重置"));
      else if(stage===2&&body.includes("重置向导")&&button("选择已有备份")?.disabled)advance(button("返回应用详情"));
      else if(stage===3)advance(button("卸载"));
      else if(stage===4&&body.includes("卸载向导")&&button("选择卸载器 EXE")?.disabled)stage++;
    }
    const ok=stage===5;
    if(ok||Date.now()-started>15000){
      clearInterval(timer);
      void invoke("ui_self_check_ready",{ok});
    }
  },150);
}