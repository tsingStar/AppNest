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
  const timer=window.setInterval(()=>{
    const ok=document.body.innerText.includes("演示数据")&&document.querySelectorAll("button.row").length>0;
    if(ok||Date.now()-started>15000){
      clearInterval(timer);
      void invoke("ui_self_check_ready",{ok});
    }
  },150);
}