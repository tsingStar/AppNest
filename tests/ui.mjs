import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { createServer } from "vite";
let browser, server;
before(async () => {
  server = await createServer({ server: { host: "127.0.0.1", port: 0 } });
  await server.listen();
  browser = await chromium.launch({
    executablePath: process.env.CHROMIUM_PATH,
  });
});
after(async () => {
  await browser?.close();
  await server?.close();
});
async function pageFor(mode) {
  const p = await browser.newPage({ viewport: { width: 900, height: 600 } });
  p.setDefaultTimeout(15000);
  if (mode)
    await p.addInitScript((mode) => {
      window.isTauri = true;
      window.__TAURI_INTERNALS__ = {
        invoke: async (cmd) => {
          if (cmd !== "inventory" || mode === "error") throw Error("读取失败");
          return {
            apps: [
              {
                name: "Fixture",
                location: "",
                publisher: "",
                version: "",
                kib: null,
                sources: ["HKLM/64/test"],
              },
            ],
            warnings: ["HKCU/32: denied"],
          };
        },
      };
    }, mode);
  await p.goto(server.resolvedUrls.local[0], { waitUntil: "domcontentloaded", timeout: 60000 });
  return p;
}
test("demo list, filtering, protection and preview", async () => {
  const p = await pageFor();
  await p.getByText(/演示数据/).waitFor({timeout:60000});
  await p.locator("input").fill("code");
  await p.locator("button.row").click();
  assert.equal(await p.locator(".resource:not(.head)").count(), 5);
  await p.locator("select").selectOption({ label: "用户数据" });
  await p.getByText("保护", { exact: true }).waitFor();
  await p.getByText("查看快照预览").click();
  await p.getByText(/默认保护 3 项/).waitFor();
  assert.ok(await p.getByText("创建快照").isDisabled());
  await p.locator(".back").click();
  assert.equal(await p.locator("button.row").count(), 1);
  await p.close();
});
test("partial inventory preserves warnings and unknown ownership", async () => {
  const p = await pageFor("partial");
  await p.getByText(/denied/).waitFor();
  await p.locator("button.row").click();
  assert.equal(await p.locator("mark").innerText(), "不确定");
  assert.ok(!(await p.locator("body").innerText()).includes("演示"));
  await p.close();
});
test("failed query never falls back to demo", async () => {
  const p = await pageFor("error");
  await p.getByText(/无法读取清单/).waitFor();
  assert.equal(await p.locator("button.row").count(), 0);
  await p.close();
});
test("capture writes snapshot and refreshes history", async () => {
  const p = await browser.newPage({ viewport: { width: 900, height: 600 } });
  p.setDefaultTimeout(15000);
  await p.addInitScript(() => {
    window.isTauri = true;
    window.__calls = [];
    let captured = false;
    window.__TAURI_INTERNALS__ = {
      invoke: async (cmd, args) => {
        window.__calls.push({ cmd, args });
        if (cmd === "inventory")
          return {
            apps: [
              {
                name: "Fixture",
                location: "",
                publisher: "",
                version: "",
                kib: null,
                registration_id: "hkcu/64/test",
                sources: ["hkcu/64/test"],
              },
            ],
            warnings: [],
          };
        if (cmd === "registration_snapshot_history")
          return captured ? [[1, 1700000000]] : [];
        if (cmd === "registration_snapshot_capture") {
          captured = true;
          return 1;
        }
        throw Error(`unknown command: ${cmd}`);
      },
    };
  });
  await p.goto(server.resolvedUrls.local[0], { waitUntil: "domcontentloaded", timeout: 60000 });
  await p.locator("button.row").click();
  await p.getByText("查看快照预览").click();
  assert.equal(
    (await p.evaluate(() => window.__calls)).filter(
      (c) => c.cmd === "registration_snapshot_capture",
    ).length,
    0,
  );
  await p.getByText("创建快照").click();
  await p.getByText("#1").waitFor();
  const calls = await p.evaluate(() => window.__calls);
  const captures = calls.filter(
    (c) => c.cmd === "registration_snapshot_capture",
  );
  assert.equal(captures.length, 1);
  assert.equal(captures[0].args.registrationId, "hkcu/64/test");
  await p.close();
});
test("manual observation uses native-selection commands with no renderer path", async () => {
  const p = await browser.newPage({ viewport: { width: 1000, height: 700 } });
  p.setDefaultTimeout(15000);
  await p.addInitScript(() => {
    window.isTauri = true;
    window.__obsCalls = [];
    const base = { operation_id: "mock-1", registration_id: null, root_display: "D:\\fixture", status: "pending", started_unix: 1700000000, finished_unix: null, created: 0, metadata_changed: 0, missing: 0, reason: null };
    let active = null;
    let history = [];
    window.__TAURI_INTERNALS__ = { invoke: async (cmd, args) => {
      if (cmd.startsWith("observation_")) window.__obsCalls.push({cmd,args});
      if (cmd === "inventory") return {apps:[],warnings:[]};
      if (cmd === "observation_active") return active;
      if (cmd === "observation_history") return history;
      if (cmd === "observation_choose_root") return base.root_display;
      if (cmd === "observation_begin") { active = base; history = [active]; return active; }
      if (cmd === "observation_finish") { const result = {...base,status:"completed",finished_unix:1700000001,created:1,metadata_changed:2,missing:0}; active=null; history=[result]; return result; }
      throw Error(`unknown ${cmd}`);
    }};
  });
  await p.goto(server.resolvedUrls.local[0], {waitUntil:"domcontentloaded",timeout:60000});
  await p.locator("aside").getByRole("button",{name:"托管安装",exact:true}).click();
  await p.getByRole("button",{name:"选择观察目录",exact:true}).click();
  await p.getByText("观察目录：D:\\fixture",{exact:true}).waitFor();
  await p.getByRole("button",{name:"开始观察",exact:true}).click();
  await p.getByText("观察中 · mock-1",{exact:true}).waitFor();
  await p.getByRole("button",{name:"完成观察",exact:true}).click();
  await p.getByText("新增 1 · 元数据变化 2 · 缺失 0",{exact:true}).waitFor();
  const calls=await p.evaluate(()=>window.__obsCalls);
  assert.deepEqual(calls.filter(c=>["observation_choose_root","observation_begin","observation_finish"].includes(c.cmd)).map(c=>c.cmd),["observation_choose_root","observation_begin","observation_finish"]);
  assert.ok(calls.every(c=>Object.keys(c.args??{}).length===0));
  await p.close();
});
test("browser demo cannot start a real install observation", async () => {
  const p=await pageFor();
  await p.locator("aside").getByRole("button",{name:"托管安装",exact:true}).click();
  for (const name of ["选择观察目录","开始观察","完成观察","取消观察","选择安装器","运行安装器","刷新安装器状态"]) assert.ok(await p.getByRole("button",{name,exact:true}).isDisabled());
  await p.close();
});
test("installer selection, cancelled launch retry, running lock, poll and manual finish", async () => {
  const p = await browser.newPage({ viewport: { width: 1000, height: 700 } });
  p.setDefaultTimeout(15000);
  await p.addInitScript(() => {
    window.isTauri = true;
    window.__installerCalls = [];
    const active = { operation_id: "install-1", registration_id: null, root_display: "D:\\fixture", status: "pending", started_unix: 1700000000, finished_unix: null, created: 0, metadata_changed: 0, missing: 0, reason: null };
    const completed = { ...active, status: "completed", finished_unix: 1700000010, created: 2, metadata_changed: 1, missing: 0 };
    const candidate = ["D:\\Apps\\setup.exe", 2048, "a".repeat(64)];
    const baseAudit = { operation_id: "install-1", installer_display: candidate[0], bytes: candidate[1], sha256: candidate[2], requested_unix: 1700000001 };
    const running = { ...baseAudit, outcome: { Running: { pid: 4321, started_unix: 1700000002 } } };
    const exited = { ...baseAudit, outcome: { Exited: { pid: 4321, started_unix: 1700000002, finished_unix: 1700000009, exit_code: 0, succeeded: true } } };
    let activeNow = null, finished = false, launches = 0, picks = 0;
    window.__TAURI_INTERNALS__ = { invoke: async (cmd, args) => {
      if (cmd.startsWith("installer_") || cmd.startsWith("observation_")) window.__installerCalls.push({ cmd, args });
      if (cmd === "inventory") return { apps: [], warnings: [] };
      if (cmd === "observation_active") return activeNow;
      if (cmd === "observation_history") return finished ? [completed] : [];
      if (cmd === "observation_choose_root") return active.root_display;
      if (cmd === "observation_begin") { activeNow = active; return active; }
      if (cmd === "observation_finish") { activeNow = null; finished = true; return completed; }
      if (cmd === "installer_choose") return ++picks === 1 ? null : candidate;
      if (cmd === "installer_launch_selected") { launches++; if (launches === 1) throw Error("用户取消启动"); return running; }
      if (cmd === "installer_poll") return exited;
      throw Error(`unknown ${cmd}`);
    }};
  });
  await p.goto(server.resolvedUrls.local[0], { waitUntil: "domcontentloaded", timeout: 60000 });
  await p.locator("aside").getByRole("button", { name: "托管安装", exact: true }).click();
  await p.getByRole("button", { name: "选择观察目录", exact: true }).click();
  await p.getByText("观察目录：D:\\fixture", { exact: true }).waitFor();
  await p.getByRole("button", { name: "开始观察", exact: true }).click();
  await p.getByText("观察中 · install-1", { exact: true }).waitFor();
  await p.getByRole("button", { name: "选择安装器", exact: true }).click();
  assert.ok(await p.getByRole("button", { name: "运行安装器", exact: true }).isDisabled());
  await p.getByRole("button", { name: "选择安装器", exact: true }).click();
  await p.getByText("完整路径：D:\\Apps\\setup.exe", { exact: true }).waitFor();
  await p.getByText("大小：2048 字节", { exact: true }).waitFor();
  await p.getByText("SHA-256：" + "a".repeat(64), { exact: true }).waitFor();
  await p.getByRole("button", { name: "运行安装器", exact: true }).click();
  await p.getByText(/用户取消启动/).waitFor();
  await p.getByRole("button", { name: "运行安装器", exact: true }).click();
  await p.getByText("运行中 · PID 4321", { exact: true }).waitFor();
  await p.getByText("2048 字节 · " + "a".repeat(64), { exact: true }).waitFor();
  for (const name of ["完成观察", "取消观察", "选择安装器", "运行安装器"]) assert.ok(await p.getByRole("button", { name, exact: true }).isDisabled());
  assert.ok(await p.getByRole("button", { name: "刷新安装器状态", exact: true }).isEnabled());
  await p.getByRole("button", { name: "刷新安装器状态", exact: true }).click();
  await p.getByText("已退出 · PID 4321 · 退出码 0", { exact: true }).waitFor();
  await p.getByText("警告：即使退出码为 0，也不代表安装已经完成。", { exact: true }).waitFor();
  await p.getByText("2048 字节 · " + "a".repeat(64), { exact: true }).waitFor();
  assert.ok(await p.getByRole("button", { name: "完成观察", exact: true }).isEnabled());
  await p.getByRole("button", { name: "完成观察", exact: true }).click();
  await p.getByText("观察完成", { exact: true }).waitFor();
  await p.getByText("新增 2 · 元数据变化 1 · 缺失 0", { exact: true }).waitFor();
  const calls = await p.evaluate(() => window.__installerCalls);
  const cmds = calls.map((c) => c.cmd);
  for (const cmd of ["observation_choose_root", "observation_begin", "installer_choose", "installer_launch_selected", "installer_poll", "observation_finish"]) assert.ok(cmds.includes(cmd));
  assert.equal(cmds.filter((c) => c === "installer_launch_selected").length, 2);
  assert.ok(calls.every((c) => Object.keys(c.args ?? {}).length === 0));
  await p.close();
});

test("optional registration evidence uses only native confirmation commands", async()=>{
  const p=await browser.newPage({viewport:{width:1000,height:700}});
  p.setDefaultTimeout(15000);
  await p.addInitScript(()=>{
    window.isTauri=true;
    window.__registryCalls=[];
    const summary={operation_id:"reg-fixture",registration_id:null,root_display:"D:\\fixture",status:"pending",started_unix:1700000000,finished_unix:null,created:0,metadata_changed:0,missing:0,reason:null};
    let active=null, evidence=null, baselineAttempts=0, afterAttempts=0;
    window.__TAURI_INTERNALS__={invoke:async(cmd,args)=>{
      if(cmd.startsWith("registration_observation_"))window.__registryCalls.push({cmd,args});
      if(cmd==="inventory")return {apps:[],warnings:[]};
      if(cmd==="observation_active")return active;
      if(cmd==="observation_history")return active?[active]:[];
      if(cmd==="observation_choose_root")return summary.root_display;
      if(cmd==="observation_begin"){active=summary;return active;}
      if(cmd==="registration_observation_status")return evidence;
      if(cmd==="installer_poll")return null;
      if(cmd==="registration_observation_baseline"){
        if(++baselineAttempts===1)throw Error("用户取消登记观察");
        evidence=[1700000001,10,null];return evidence;
      }
      if(cmd==="registration_observation_after"){
        if(++afterAttempts===1)throw Error("raw report contains warning");
        evidence=[1700000001,10,[1700000005,11,2,1,1]];return evidence;
      }
      if(cmd==="observation_finish"){active=null;return {...summary,status:"completed",finished_unix:1700000006};}
      throw Error("unexpected "+cmd);
    }};
  });
  try{
    await p.goto(server.resolvedUrls.local[0],{waitUntil:"domcontentloaded",timeout:60000});
    await p.locator("aside").getByRole("button",{name:"托管安装",exact:true}).click();
    const button=name=>p.getByRole("button",{name,exact:true});
    await button("选择观察目录").click();await button("开始观察").click();
    await p.getByText(/reg-fixture/).waitFor();
    assert.ok(await button("采集后置登记").isDisabled());
    await button("采集登记基线").click();
    await p.getByRole("alert").filter({hasText:"用户取消登记观察"}).waitFor();
    await button("采集登记基线").click();
    await p.getByText(/基线登记 10 条/).waitFor();
    assert.ok(await button("采集登记基线").isDisabled());
    await button("采集后置登记").click();
    await p.getByRole("alert").filter({hasText:"raw report contains warning"}).waitFor();
    await p.getByText(/尚无后置登记/).waitFor();
    await button("采集后置登记").click();
    await p.getByText("后置登记 11 条 · 新增 2 · 变化 1 · 缺失 1",{exact:true}).waitFor();
    assert.ok(await button("采集后置登记").isDisabled());
    await button("刷新历史").click();
    await p.getByText(/后置登记 11 条/).waitFor();
    await button("完成观察").click();
    const calls=await p.evaluate(()=>window.__registryCalls);
    assert.equal(calls.filter(c=>c.cmd==="registration_observation_baseline").length,2);
    assert.equal(calls.filter(c=>c.cmd==="registration_observation_after").length,2);
    assert.ok(calls.some(c=>c.cmd==="registration_observation_status"));
    assert.ok(calls.every(c=>Object.keys(c.args??{}).length===0));
  }finally{await p.close();}
});

test("content backup demo cannot perform real file operations", async()=>{
  const p=await pageFor();
  await p.locator("aside").getByRole("button",{name:"快照与还原",exact:true}).click();
  for(const name of ["选择备份源","选择备份库","创建内容备份","选择已有备份","验证备份","选择还原目标","还原到新目录","选择原位置目标","生成原位置预览"]){
    assert.ok(await p.getByRole("button",{name,exact:true}).isDisabled());
  }
  await p.close();
});

test("content backup desktop actions use native-only selection and explicit operations", async()=>{
  const p=await browser.newPage({viewport:{width:1100,height:800}});
  p.setDefaultTimeout(15000);
  await p.addInitScript(()=>{
    window.isTauri=true;window.__backupCalls=[];
    const result=["fixture1","D:\\vault\\fixture1",2,10];
    let sourcePicks=0,creates=0,verifies=0,restores=0;
    window.__TAURI_INTERNALS__={invoke:async(cmd,args)=>{
      if(cmd==="inventory")return {apps:[],warnings:[]};
      window.__backupCalls.push({cmd,args});
      if(cmd==="backup_choose_source")return ++sourcePicks===1?null:"D:\\source";
      if(cmd==="backup_choose_vault")return "D:\\vault";
      if(cmd==="backup_create"){if(++creates===1)throw Error("用户取消");return result;}
      if(cmd==="backup_choose_capture")return result[1];
      if(cmd==="backup_verify"){if(++verifies===1)throw Error("校验失败");return result;}
      if(cmd==="backup_choose_restore_destination")return "D:\\restore";
      if(cmd==="backup_restore"){if(++restores===1)throw Error("用户取消还原");return "D:\\restore\\restore1\\files";}
      throw Error("unexpected "+cmd);
    }};
  });
  try{
    await p.goto(server.resolvedUrls.local[0],{waitUntil:"domcontentloaded",timeout:60000});
    await p.locator("aside").getByRole("button",{name:"快照与还原",exact:true}).click();
    const button=name=>p.getByRole("button",{name,exact:true});
    await button("选择备份源").click();
    assert.ok(await button("创建内容备份").isDisabled());
    await button("选择备份源").click();await button("选择备份库").click();
    await p.getByText("备份库目录：D:\\vault",{exact:true}).waitFor();
    await button("创建内容备份").click();
    await p.getByRole("alert").filter({hasText:"用户取消"}).waitFor();
    await button("创建内容备份").click();
    await p.getByText("已验证：fixture1",{exact:true}).waitFor();
    await button("选择已有备份").click();
    await button("选择还原目标").click();
    assert.ok(await button("还原到新目录").isDisabled());
    await button("验证备份").click();
    await p.getByRole("alert").filter({hasText:"校验失败"}).waitFor();
    assert.ok(await button("还原到新目录").isDisabled());
    await button("验证备份").click();
    await p.getByText("已验证：fixture1",{exact:true}).waitFor();
    await button("还原到新目录").click();
    await p.getByRole("alert").filter({hasText:"用户取消还原"}).waitFor();
    await button("还原到新目录").click();
    await p.getByText("还原成功：D:\\restore\\restore1\\files",{exact:true}).waitFor();
    const calls=await p.evaluate(()=>window.__backupCalls);
    assert.ok(calls.every(c=>Object.keys(c.args??{}).length===0));
    assert.equal(calls.filter(c=>c.cmd==="backup_create").length,2);
    assert.equal(calls.filter(c=>c.cmd==="backup_restore").length,2);
  }finally{await p.close();}
});

test("original restore preview never invokes a write command", async()=>{
  const p=await browser.newPage({viewport:{width:1100,height:800}});
  p.setDefaultTimeout(15000);
  await p.addInitScript(()=>{
    window.isTauri=true;window.__previewCalls=[];
    let previews=0;
    window.__TAURI_INTERNALS__={invoke:async(cmd,args)=>{
      if(cmd==="inventory")return {apps:[],warnings:[]};
      window.__previewCalls.push({cmd,args});
      if(cmd==="backup_choose_capture")return "D:\\vault\\cap";
      if(cmd==="backup_verify")return ["cap","D:\\vault\\cap",3,30];
      if(cmd==="backup_choose_original_target")return "D:\\current";
      if(cmd==="backup_preview_original"){
        if(++previews===1)throw Error("用户取消预览");
        return ["D:\\current",1,1,1,1,[["missing.txt","MissingCandidate"],["changed.txt","Conflict"],["extra.txt","ExtraProtected"]]];
      }
      throw Error("unexpected "+cmd);
    }};
  });
  try{
    await p.goto(server.resolvedUrls.local[0],{waitUntil:"domcontentloaded",timeout:60000});
    await p.locator("aside").getByRole("button",{name:"快照与还原",exact:true}).click();
    const button=name=>p.getByRole("button",{name,exact:true});
    assert.ok(await button("生成原位置预览").isDisabled());
    await button("选择已有备份").click();
    await button("验证备份").click();
    await p.getByText("已验证：cap",{exact:true}).waitFor();
    await button("选择原位置目标").click();
    await button("生成原位置预览").click();
    await p.getByRole("alert").filter({hasText:"用户取消预览"}).waitFor();
    await button("生成原位置预览").click();
    await p.getByText("一致 1 · 缺失候选 1 · 冲突 1 · 受保护额外 1",{exact:true}).waitFor();
    await p.getByText("changed.txt — 冲突（保护）",{exact:true}).waitFor();
    await p.getByText("extra.txt — 额外文件（保护）",{exact:true}).waitFor();
    const calls=await p.evaluate(()=>window.__previewCalls);
    assert.ok(calls.every(c=>Object.keys(c.args??{}).length===0));
    assert.equal(calls.filter(c=>c.cmd==="backup_preview_original").length,2);
    assert.ok(calls.every(c=>["backup_choose_capture","backup_verify","backup_choose_original_target","backup_preview_original"].includes(c.cmd)));
  }finally{await p.close();}
});

test("missing restore requires a current fully shown preview and native confirmation", async()=>{
  const p=await browser.newPage({viewport:{width:1100,height:800}});
  p.setDefaultTimeout(15000);
  await p.addInitScript(()=>{
    window.isTauri=true;window.__missingCalls=[];
    let previews=0,applies=0;
    window.__TAURI_INTERNALS__={invoke:async(cmd,args)=>{
      if(cmd==="inventory")return {apps:[],warnings:[]};
      window.__missingCalls.push({cmd,args});
      if(cmd==="backup_choose_capture")return "D:\\vault\\cap";
      if(cmd==="backup_verify")return ["cap","D:\\vault\\cap",3,30];
      if(cmd==="backup_choose_original_target")return "D:\\current";
      if(cmd==="backup_preview_original"){
        if(++previews===1)return ["D:\\current",1,101,1,1,[["missing.txt","MissingCandidate"]]];
        return ["D:\\current",1,1,1,1,[["missing.txt","MissingCandidate"],["changed.txt","Conflict"],["extra.txt","ExtraProtected"]]];
      }
      if(cmd==="backup_restore_missing"){
        if(++applies===1)throw Error("用户取消恢复，请重新生成预览");
        return [1,"D:\\current\\appnest-restore-fixture"];
      }
      throw Error("unexpected "+cmd);
    }};
  });
  try{
    await p.goto(server.resolvedUrls.local[0],{waitUntil:"domcontentloaded",timeout:60000});
    await p.locator("aside").getByRole("button",{name:"快照与还原",exact:true}).click();
    const button=name=>p.getByRole("button",{name,exact:true});
    await button("选择已有备份").click();await button("验证备份").click();
    await button("选择原位置目标").click();await button("生成原位置预览").click();
    await p.getByText("一致 1 · 缺失候选 101 · 冲突 1 · 受保护额外 1",{exact:true}).waitFor();
    assert.ok(await button("只恢复缺失文件").isDisabled());
    await button("生成原位置预览").click();
    await p.getByText("一致 1 · 缺失候选 1 · 冲突 1 · 受保护额外 1",{exact:true}).waitFor();
    await button("只恢复缺失文件").click();
    await p.getByRole("alert").filter({hasText:"用户取消恢复"}).waitFor();
    assert.equal(await button("只恢复缺失文件").count(),0);
    await button("生成原位置预览").click();await button("只恢复缺失文件").click();
    await p.getByText(/已恢复 1 个缺失文件/).waitFor();
    const calls=await p.evaluate(()=>window.__missingCalls);
    assert.equal(calls.filter(c=>c.cmd==="backup_restore_missing").length,2);
    assert.ok(calls.every(c=>Object.keys(c.args??{}).length===0));
  }finally{await p.close();}
});

test("conflict replacement requires eligible preview, separate preparation and commit", async()=>{
  const p=await browser.newPage({viewport:{width:1100,height:800}});
  p.setDefaultTimeout(15000);
  await p.addInitScript(()=>{
    window.isTauri=true;window.__conflictCalls=[];
    let previews=0,prepares=0,commits=0;
    window.__TAURI_INTERNALS__={invoke:async(cmd,args)=>{
      if(cmd==="inventory")return {apps:[],warnings:[]};
      window.__conflictCalls.push({cmd,args});
      if(cmd==="backup_choose_capture")return "D:\\vault\\cap";
      if(cmd==="backup_verify")return ["cap","D:\\vault\\cap",3,30];
      if(cmd==="backup_choose_original_target")return "D:\\current";
      if(cmd==="backup_preview_original"){
        if(++previews===1)return ["D:\\current",1,1,21,1,[],21,["changed.txt"]];
        return ["D:\\current",1,1,1,1,[["changed.txt","Conflict"]],1,["changed.txt"]];
      }
      if(cmd==="backup_prepare_conflicts"){
        prepares++;
        return [1,"D:\\current\\appnest-conflict-fixture"];
      }
      if(cmd==="backup_commit_conflicts"){
        if(++commits===1)throw Error("用户取消替换");
        return [1,"D:\\current\\appnest-conflict-fixture"];
      }
      throw Error("unexpected "+cmd);
    }};
  });
  try{
    await p.goto(server.resolvedUrls.local[0],{waitUntil:"domcontentloaded",timeout:60000});
    await p.locator("aside").getByRole("button",{name:"快照与还原",exact:true}).click();
    const button=name=>p.getByRole("button",{name,exact:true});
    await button("选择已有备份").click();await button("验证备份").click();await button("选择原位置目标").click();
    await button("生成原位置预览").click();
    await p.getByText("同路径内容冲突：21 项可准备",{exact:true}).waitFor();
    assert.ok(await button("备份并准备冲突替换").isDisabled());
    await button("生成原位置预览").click();
    await button("备份并准备冲突替换").click();
    await p.getByText("冲突替换待确认",{exact:true}).waitFor();
    assert.ok((await p.evaluate(()=>window.__conflictCalls)).every(c=>c.cmd!=="backup_commit_conflicts"));
    await button("确认执行冲突替换").click();
    await p.getByRole("alert").filter({hasText:"用户取消替换"}).waitFor();
    assert.equal(await button("确认执行冲突替换").count(),0);
    await button("生成原位置预览").click();await button("备份并准备冲突替换").click();
    await button("确认执行冲突替换").click();
    await p.getByText(/已替换 1 个文件/).waitFor();
    const calls=await p.evaluate(()=>window.__conflictCalls);
    assert.equal(calls.filter(c=>c.cmd==="backup_prepare_conflicts").length,2);
    assert.equal(calls.filter(c=>c.cmd==="backup_commit_conflicts").length,2);
    assert.ok(calls.every(c=>Object.keys(c.args??{}).length===0));
  }finally{await p.close();}
});

test("quarantine requires explicit roots, all selected files and fresh native confirmation",async()=>{
  const p=await browser.newPage({viewport:{width:1100,height:800}});
  p.setDefaultTimeout(15000);
  await p.addInitScript(()=>{
    window.isTauri=true;window.__quarantineCalls=[];
    let picks=0,applies=0;
    window.__TAURI_INTERNALS__={invoke:async(cmd,args)=>{
      if(cmd==="inventory")return {apps:[],warnings:[]};
      window.__quarantineCalls.push({cmd,args});
      if(cmd==="uninstaller_poll")return null;
      if(cmd==="quarantine_choose_source")return "D:\\source";
      if(cmd==="quarantine_choose_vault")return "D:\\vault";
      if(cmd==="quarantine_choose_files"){
        if(++picks===1)return null;
        if(picks===2)return [2,9,[["one.txt",4]]];
        return [2,9,[["one.txt",4],["nested/two.txt",5]]];
      }
      if(cmd==="quarantine_apply"){
        if(++applies===1)throw Error("用户取消隔离，请重新预览");
        return [2,"D:\\vault\\appnest-quarantine-fixture\\payload"];
      }
      throw Error("unexpected "+cmd);
    }};
  });
  try{
    await p.goto(server.resolvedUrls.local[0],{waitUntil:"domcontentloaded",timeout:60000});
    await p.locator("aside").getByRole("button",{name:"卸载与回收站",exact:true}).click();
    const button=name=>p.getByRole("button",{name,exact:true});
    assert.ok(await button("逐个选择文件并预览").isDisabled());
    await button("选择残留文件根").click();await button("选择回收库").click();
    await button("逐个选择文件并预览").click();
    await button("逐个选择文件并预览").click();
    await p.getByText("已选 2 个文件 · 9 字节",{exact:true}).waitFor();
    assert.ok(await button("确认移入回收站").isDisabled());
    await button("逐个选择文件并预览").click();
    await p.getByText("nested/two.txt — 5 字节",{exact:true}).waitFor();
    await button("确认移入回收站").click();
    await p.getByRole("alert").filter({hasText:"用户取消隔离"}).waitFor();
    assert.equal(await button("确认移入回收站").count(),0);
    await button("逐个选择文件并预览").click();
    await button("确认移入回收站").click();
    await p.getByText("已隔离 2 个文件。",{exact:true}).waitFor();
    const calls=await p.evaluate(()=>window.__quarantineCalls);
    assert.equal(calls.filter(c=>c.cmd==="quarantine_apply").length,2);
    assert.ok(calls.every(c=>Object.keys(c.args??{}).length===0));
  }finally{await p.close();}
});
test("official uninstaller launch remains explicit and blocks quarantine until observed exit",async()=>{
  const p=await browser.newPage({viewport:{width:1100,height:800}});
  p.setDefaultTimeout(15000);
  await p.addInitScript(()=>{
    window.isTauri=true;window.__uninstallCalls=[];
    let attempts=0,running=false;
    const row=outcome=>({operation_id:"uninstall-fixture",installer_display:"D:\\fixture\\uninstall.exe",bytes:128,sha256:"a".repeat(64),requested_unix:10,outcome});
    window.__TAURI_INTERNALS__={invoke:async(cmd,args)=>{
      if(cmd==="inventory")return {apps:[],warnings:[]};
      window.__uninstallCalls.push({cmd,args});
      if(cmd==="uninstaller_poll"){
        if(running){running=false;return [row({Exited:{pid:123,started_unix:11,finished_unix:12,exit_code:0,succeeded:true}}),false];}
        return null;
      }
      if(cmd==="quarantine_choose_source")return "D:\\source";
      if(cmd==="quarantine_choose_vault")return "D:\\vault";
      if(cmd==="uninstaller_choose")return ["D:\\fixture\\uninstall.exe",128,"a".repeat(64)];
      if(cmd==="uninstaller_launch_selected"){
        if(++attempts===1)throw Error("用户取消启动卸载器");
        running=true;return [row({Running:{pid:123,started_unix:11}}),true];
      }
      throw Error("unexpected "+cmd);
    }};
  });
  try{
    await p.goto(server.resolvedUrls.local[0],{waitUntil:"domcontentloaded",timeout:60000});
    await p.locator("aside").getByRole("button",{name:"卸载与回收站",exact:true}).click();
    const b=name=>p.getByRole("button",{name,exact:true});
    assert.ok(await b("确认启动卸载器").isDisabled());
    await b("选择残留文件根").click();await b("选择回收库").click();
    await b("选择卸载器 EXE").click();
    await p.getByText(/SHA256：a{64}/).waitFor();
    await b("确认启动卸载器").click();
    await p.getByRole("alert").filter({hasText:"用户取消启动卸载器"}).waitFor();
    assert.ok(await b("逐个选择文件并预览").isDisabled());
    await b("刷新卸载器状态").click();
    await b("确认启动卸载器").click();
    await p.getByText("父进程 PID 123 · 本次正在追踪",{exact:true}).waitFor();
    assert.ok(await b("选择卸载器 EXE").isDisabled());
    assert.ok(await b("逐个选择文件并预览").isDisabled());
    await b("刷新卸载器状态").click();
    await p.getByText("父进程已退出 · 退出码 0",{exact:true}).waitFor();
    assert.ok(!(await b("逐个选择文件并预览").isDisabled()));
    const calls=await p.evaluate(()=>window.__uninstallCalls);
    assert.equal(calls.filter(c=>c.cmd==="uninstaller_launch_selected").length,2);
    assert.ok(calls.every(c=>Object.keys(c.args??{}).length===0));
    assert.ok(calls.every(c=>c.cmd!=="quarantine_apply"));
  }finally{await p.close();}
});
test("migration and return use explicit native roots, separately confirmed preparation and switch",async()=>{
  const p=await browser.newPage({viewport:{width:1200,height:850}});
  p.setDefaultTimeout(15000);
  await p.addInitScript(()=>{
    window.isTauri=true;window.__migrationCalls=[];
    let commits=0;
    window.__TAURI_INTERNALS__={invoke:async(cmd,args)=>{
      if(cmd==="inventory")return {apps:[],warnings:[]};
      window.__migrationCalls.push({cmd,args});
      const source="C:\\fixture\\source",target="D:\\vault\\appnest-migration-m\\data",audit="D:\\vault\\appnest-migration-m",retained="C:\\fixture\\appnest-migration-original-m";
      if(cmd==="migration_choose_source")return source;
      if(cmd==="migration_choose_destination")return "D:\\vault";
      if(cmd==="migration_preview")return [source,"D:\\vault",2,1,14,["one","two"]];
      if(cmd==="migration_prepare")return [source,target,retained,audit,2];
      if(cmd==="migration_commit"){
        if(++commits===1)throw Error("用户取消切换");
        return [source,target,retained,audit];
      }
      if(cmd==="migration_choose_return_audit")return audit;
      if(cmd==="migration_choose_return_parent")return "C:\\fixture";
      if(cmd==="migration_return_preview")return [target,source,3,2,23,["one","two","runtime"]];
      if(cmd==="migration_return_prepare")return [source,target,"C:\\fixture\\appnest-return-link-r","C:\\fixture\\appnest-migration-return-r",3];
      if(cmd==="migration_return_commit")return [source,"C:\\fixture\\appnest-migration-return-r"];
      throw Error("unexpected "+cmd);
    }};
  });
  try{
    await p.goto(server.resolvedUrls.local[0],{waitUntil:"domcontentloaded",timeout:60000});
    await p.locator("aside").getByRole("button",{name:"数据迁移",exact:true}).click();
    const b=name=>p.getByRole("button",{name,exact:true});
    assert.ok(await b("生成迁移预览").isDisabled());
    await b("选择原数据目录").click();await b("选择迁移目标库").click();
    await b("生成迁移预览").click();
    await p.getByText("2 个文件 · 1 个目录 · 14 字节",{exact:true}).waitFor();
    assert.equal(await b("确认切换原路径").count(),0);
    await b("准备已校验副本").click();
    await p.getByText("3. 迁移切换待确认",{exact:true}).waitFor();
    await b("确认切换原路径").click();
    await p.getByRole("alert").filter({hasText:"用户取消切换"}).waitFor();
    assert.equal(await b("确认切换原路径").count(),0);
    await b("生成迁移预览").click();await b("准备已校验副本").click();
    await b("确认切换原路径").click();
    await p.getByRole("heading",{name:"迁移完成",exact:true}).waitFor();
    assert.ok(await b("生成迁回预览").isDisabled());
    await b("选择迁移审计目录").click();await b("选择原链接父目录").click();
    await b("生成迁回预览").click();
    await p.getByText("3 个文件 · 2 个目录 · 23 字节",{exact:true}).waitFor();
    assert.equal(await b("确认迁回原目录").count(),0);
    await b("准备迁回副本").click();await b("确认迁回原目录").click();
    await p.getByRole("heading",{name:"迁回完成",exact:true}).waitFor();
    const calls=await p.evaluate(()=>window.__migrationCalls);
    assert.ok(calls.every(c=>Object.keys(c.args??{}).length===0));
    assert.equal(calls.filter(c=>c.cmd==="migration_commit").length,2);
    assert.equal(calls.filter(c=>c.cmd==="migration_return_commit").length,1);
  }finally{await p.close();}
});
test("migration demo cannot select actual roots",async()=>{
  const p=await pageFor();
  try{
    await p.locator("aside").getByRole("button",{name:"数据迁移",exact:true}).click();
    for(const name of ["选择原数据目录","选择迁移目标库","生成迁移预览","选择迁移审计目录","选择原链接父目录","生成迁回预览","预览旧副本空间释放"]){
      assert.ok(await p.getByRole("button",{name,exact:true}).isDisabled());
    }
  }finally{await p.close();}
});
test("managed app roots show durable association and baseline/previous differences without renderer paths",async()=>{
  const p=await browser.newPage({viewport:{width:1100,height:830}});
  p.setDefaultTimeout(15000);
  await p.addInitScript(()=>{
    window.isTauri=true;window.__managedCalls=[];
    let root=null,scans=0;
    const counts=(created,changed,missing)=>({created,changed,missing});
    const app={name:"Fixture App",location:"",publisher:"Fixture",version:"1",kib:null,sources:["HKLM/64/fixture"],registration_id:"hklm/64/fixture"};
    const summary=()=>({root,scans,last_unix:scans?100+scans:null,files:scans?2:0,bytes:scans?12:0,
      baseline:scans>1?counts(1,1,0):counts(0,0,0),previous:scans>1?counts(1,1,0):counts(0,0,0),examples:scans>1?[["runtime.txt","Created"]]:[]});
    window.__TAURI_INTERNALS__={invoke:async(cmd,args)=>{
      if(cmd==="inventory")return {apps:[app],warnings:[]};
      window.__managedCalls.push({cmd,args});
      if(cmd==="managed_runtime_status")return {active_id:null,stopping:false,history:[]};
      if(cmd==="managed_list")return root?[summary()]:[];
      if(cmd==="managed_attach"){
        root={id:"fixture-root",registration_id:"hklm/64/fixture",app_name:"Fixture App",root_display:"D:\\fixture",approved_unix:100,shared:true};
        return root;
      }
      if(cmd==="managed_scan"){scans++;return summary();}
      throw Error("unexpected "+cmd);
    }};
  });
  try{
    await p.goto(server.resolvedUrls.local[0],{waitUntil:"domcontentloaded",timeout:60000});
    await p.locator("aside").getByRole("button",{name:"资源追踪",exact:true}).click();
    const b=name=>p.getByRole("button",{name,exact:true});
    assert.ok(await b("选择并关联目录").isDisabled());
    await p.locator("select").selectOption("hklm/64/fixture");
    await b("选择并关联目录").click();
    await p.getByText("跨应用目录重叠 · 默认保护",{exact:true}).waitFor();
    await b("建立观察基线").click();
    await p.getByText("观察 1 次 · 当前 2 个文件 · 12 字节",{exact:true}).waitFor();
    await b("观察运行变化").click();
    await p.getByText("runtime.txt — 新增",{exact:true}).waitFor();
    await p.getByText("相对基线：新增 1 · 变化 1 · 缺失 0",{exact:true}).waitFor();
    const calls=await p.evaluate(()=>window.__managedCalls);
    assert.ok(calls.filter(c=>c.cmd==="managed_list").every(c=>Object.keys(c.args??{}).length===0));
    assert.deepEqual(calls.filter(c=>c.cmd==="managed_attach")[0].args,{registrationId:"hklm/64/fixture"});
    assert.ok(calls.filter(c=>c.cmd==="managed_scan").every(c=>c.args.rootId==="fixture-root"&&Object.keys(c.args).length===1));
  }finally{await p.close();}
});
test("managed resources demo cannot associate files",async()=>{
  const p=await pageFor();
  try{
    await p.locator("aside").getByRole("button",{name:"资源追踪",exact:true}).click();
    assert.ok(await p.getByRole("button",{name:"选择并关联目录",exact:true}).isDisabled());
    assert.ok(await p.getByRole("button",{name:"刷新关联",exact:true}).isDisabled());
    assert.ok(await p.getByRole("button",{name:"查找可能的关联目录",exact:true}).isDisabled());
  }finally{await p.close();}
});
test("release requires independent archive and explicit native confirmation; cancellation consumes preview",async()=>{
  const p=await browser.newPage({viewport:{width:1100,height:830}});
  p.setDefaultTimeout(15000);
  await p.addInitScript(()=>{
    window.isTauri=true;window.__releaseCalls=[];let commits=0;
    const old="C:\\fixture\\appnest-migration-original-m",audit="D:\\vault\\appnest-migration-m",archive="D:\\vault\\appnest-migration-m\\appnest-migration-archive-a\\data";
    window.__TAURI_INTERNALS__={invoke:async(cmd,args)=>{
      if(cmd==="inventory")return {apps:[],warnings:[]};
      window.__releaseCalls.push({cmd,args});
      if(cmd==="migration_choose_return_audit")return audit;
      if(cmd==="migration_choose_return_parent")return "C:\\fixture";
      if(cmd==="migration_release_preview")return [old,audit,2,1,20,["old1","old2"]];
      if(cmd==="migration_release_prepare")return [old,archive,audit+"\\appnest-migration-archive-a",2,20];
      if(cmd==="migration_release_commit"){
        if(++commits===1)throw Error("用户取消释放");
        return [2,20,archive,audit+"\\appnest-migration-archive-a"];
      }
      throw Error("unexpected "+cmd);
    }};
  });
  try{
    await p.goto(server.resolvedUrls.local[0],{waitUntil:"domcontentloaded",timeout:60000});
    await p.locator("aside").getByRole("button",{name:"数据迁移",exact:true}).click();
    const b=name=>p.getByRole("button",{name,exact:true});
    assert.ok(await b("预览旧副本空间释放").isDisabled());
    await b("选择迁移审计目录").click();await b("选择原链接父目录").click();
    await b("预览旧副本空间释放").click();
    assert.equal(await b("确认释放已归档旧副本").count(),0);
    await b("准备独立校验归档").click();
    await p.getByRole("heading",{name:"旧副本释放待确认",exact:true}).waitFor();
    await b("确认释放已归档旧副本").click();
    await p.getByRole("alert").filter({hasText:"用户取消释放"}).waitFor();
    assert.equal(await b("确认释放已归档旧副本").count(),0);
    await b("预览旧副本空间释放").click();await b("准备独立校验归档").click();
    await b("确认释放已归档旧副本").click();
    await p.getByRole("heading",{name:"旧副本释放完成",exact:true}).waitFor();
    await p.getByText("已释放 2 个文件 · 20 逻辑字节",{exact:true}).waitFor();
    const calls=await p.evaluate(()=>window.__releaseCalls);
    assert.ok(calls.every(c=>Object.keys(c.args??{}).length===0));
    assert.equal(calls.filter(c=>c.cmd==="migration_release_prepare").length,2);
    assert.equal(calls.filter(c=>c.cmd==="migration_release_commit").length,2);
  }finally{await p.close();}
});
test("directory recommendations are app-bound hints and never accept renderer paths",async()=>{
  const p=await browser.newPage({viewport:{width:1100,height:830}});
  p.setDefaultTimeout(15000);
  await p.addInitScript(()=>{
    window.isTauri=true;window.__candidateCalls=[];
    let attached=false;
    const app=(name,id)=>({name,location:"",publisher:"Fixture",version:"1",kib:null,sources:[id],registration_id:id});
    const root={id:"candidate-root",registration_id:"hklm/64/a",app_name:"App A",root_display:"D:\\fixture\\AppA",approved_unix:100,shared:false};
    const zero={created:0,changed:0,missing:0};
    window.__TAURI_INTERNALS__={invoke:async(cmd,args)=>{
      if(cmd==="inventory")return {apps:[app("App A","hklm/64/a"),app("App B","hkcu/32/b")],warnings:[]};
      window.__candidateCalls.push({cmd,args});
      if(cmd==="managed_runtime_status")return {active_id:null,stopping:false,history:[]};
      if(cmd==="managed_list")return attached?[{root,scans:0,last_unix:null,files:0,bytes:0,baseline:zero,previous:zero,examples:[]}]:[];
      if(cmd==="managed_suggest")return [{path_display:"D:\\fixture\\AppA",reason:"名称匹配（仅线索）"}];
      if(cmd==="managed_attach_suggestion"){attached=true;return root;}
      throw Error("unexpected "+cmd);
    }};
  });
  try{
    await p.goto(server.resolvedUrls.local[0],{waitUntil:"domcontentloaded",timeout:60000});
    await p.locator("aside").getByRole("button",{name:"资源追踪",exact:true}).click();
    const b=name=>p.getByRole("button",{name,exact:true});
    await p.locator("select").selectOption("hklm/64/a");
    await b("查找可能的关联目录").click();
    await p.getByText(/名称匹配（仅线索）/).waitFor();
    await p.locator("select").selectOption("hkcu/32/b");
    assert.equal(await b("关联此建议目录").count(),0);
    await p.locator("select").selectOption("hklm/64/a");
    await b("查找可能的关联目录").click();
    await b("关联此建议目录").click();
    await p.getByText("已关联 · 归属未知",{exact:true}).waitFor();
    const calls=await p.evaluate(()=>window.__candidateCalls);
    assert.ok(calls.filter(c=>c.cmd==="managed_suggest").every(c=>Object.keys(c.args).length===1&&c.args.registrationId==="hklm/64/a"));
    assert.deepEqual(calls.find(c=>c.cmd==="managed_attach_suggestion").args,{registrationId:"hklm/64/a",index:0});
  }finally{await p.close();}
});
test("managed migrated observation only passes a root ID and preserves logical root display",async()=>{
  const p=await browser.newPage({viewport:{width:1100,height:830}});
  p.setDefaultTimeout(15000);
  await p.addInitScript(()=>{
    window.isTauri=true;window.__migratedCalls=[];
    const root={id:"bound",registration_id:"hklm/64/fixture",app_name:"Fixture",root_display:"C:\\fixture",approved_unix:100,shared:false};
    const zero={created:0,changed:0,missing:0};
    const row={root,scans:1,last_unix:101,files:1,bytes:1,baseline:zero,previous:zero,examples:[]};
    window.__TAURI_INTERNALS__={invoke:async(cmd,args)=>{
      if(cmd==="inventory")return {apps:[],warnings:[]};
      window.__migratedCalls.push({cmd,args});
      if(cmd==="managed_runtime_status")return {active_id:null,stopping:false,history:[]};
      if(cmd==="managed_list")return [row];
      if(cmd==="managed_scan_migrated")return {...row,scans:2,last_unix:102,actual_root:"D:\\vault\\appnest-migration-fixture\\data"};
      throw Error("unexpected "+cmd);
    }};
  });
  try{
    await p.goto(server.resolvedUrls.local[0],{waitUntil:"domcontentloaded",timeout:60000});
    await p.locator("aside").getByRole("button",{name:"资源追踪",exact:true}).click();
    await p.getByText("C:\\fixture",{exact:true}).waitFor();
    await p.getByRole("button",{name:"观察已迁移目录",exact:true}).click();
    await p.getByText(/最近核验的实际目标：D:/).waitFor();
    assert.equal(await p.getByText("C:\\fixture",{exact:true}).count(),1);
    const calls=await p.evaluate(()=>window.__migratedCalls);
    assert.deepEqual(calls.find(c=>c.cmd==="managed_scan_migrated").args,{rootId:"bound"});
  }finally{await p.close();}
});
test("central audit and settings are readable without executing historical records",async()=>{
  const p=await browser.newPage({viewport:{width:1100,height:830}});
  p.setDefaultTimeout(15000);
  await p.addInitScript(()=>{
    window.isTauri=true;window.__auditCalls=[];
    const launch={operation_id:"launch-fixture",installer_display:"D:\\fixture\\uninstall.exe",bytes:128,sha256:"a".repeat(64),requested_unix:10,
      outcome:{Running:{pid:123,started_unix:11}}};
    const observation={operation_id:"observe-fixture",registration_id:null,root_display:"D:\\fixture",status:"completed",started_unix:1,finished_unix:2,created:1,metadata_changed:0,missing:0,reason:null};
    window.__TAURI_INTERNALS__={invoke:async(cmd,args)=>{
      if(cmd==="inventory")return {apps:[],warnings:[]};
      window.__auditCalls.push({cmd,args});
      if(cmd==="audit_overview")return [[observation],[],[launch]];
      if(cmd==="audit_inspect_folder")return {root_display:"D:\\audit",receipts:[{name:"switch-complete.json",bytes:30,protected:false}]};
      if(cmd==="app_preferences")return ["0.1.0","D:\\AppNestData","D:\\AppNestData\\appnest.sqlite",true];
      throw Error("unexpected "+cmd);
    }};
  });
  try{
    await p.goto(server.resolvedUrls.local[0],{waitUntil:"domcontentloaded",timeout:60000});
    await p.locator("aside").getByRole("button",{name:"操作日志",exact:true}).click();
    await p.getByText(/最后记录：PID 123（不等于实时状态）/).waitFor();
    await p.getByRole("button",{name:"选择审计目录",exact:true}).click();
    await p.getByText("switch-complete.json · 30 字节",{exact:true}).waitFor();
    await p.locator("aside").getByRole("button",{name:"偏好设置",exact:true}).click();
    await p.getByText("数据/缓存目录：D:\\AppNestData",{exact:true}).waitFor();
    await p.getByText("已使用明确的专用目录覆盖",{exact:true}).waitFor();
    const calls=await p.evaluate(()=>window.__auditCalls);
    assert.ok(calls.every(c=>Object.keys(c.args??{}).length===0));
    assert.ok(calls.every(c=>["audit_overview","audit_inspect_folder","app_preferences"].includes(c.cmd)));
  }finally{await p.close();}
});
test("demo audit and settings remain read-only and disable native selection",async()=>{
  const p=await pageFor();
  try{
    await p.locator("aside").getByRole("button",{name:"操作日志",exact:true}).click();
    assert.ok(await p.getByRole("button",{name:"选择审计目录",exact:true}).isDisabled());
    await p.locator("aside").getByRole("button",{name:"偏好设置",exact:true}).click();
    assert.ok(await p.getByRole("button",{name:"刷新信息",exact:true}).isDisabled());
  }finally{await p.close();}
});

test("application detail reset and uninstall open scoped guided workflows, never execute on navigation", async () => {
  const p = await browser.newPage({ viewport: { width: 1000, height: 700 } });
  try {
    await p.addInitScript(() => {
      window.isTauri = true;
      window.__workflowCalls = [];
      window.__TAURI_INTERNALS__ = {invoke: async (cmd, args) => {
        window.__workflowCalls.push({cmd,args});
        if (cmd === "inventory") return {apps:[{name:"Fixture",publisher:"Example",version:"1",location:"D:\\fixture",kib:null,sources:["HKCU/64/test"],registration_id:"hkcu/64/test"}],warnings:[]};
        if (cmd === "managed_list" || cmd === "app_baseline_history") return [];
        if (cmd === "uninstaller_poll") return null;
        throw Error("unexpected " + cmd);
      }};
    });
    await p.goto(server.resolvedUrls.local[0], {waitUntil:"domcontentloaded",timeout:60000});
    await p.locator("button.row").click();
    await p.getByRole("button",{name:"重置",exact:true}).click();
    await p.getByRole("heading",{name:"重置向导 · Fixture",exact:true}).waitFor();
    await p.getByText("登记安装路径：D:\\fixture",{exact:true}).waitFor();
    assert.ok(await p.getByRole("button",{name:"选择已有备份",exact:true}).isEnabled());
    assert.ok(await p.getByRole("button",{name:"生成原位置预览",exact:true}).isDisabled());
    await p.getByRole("button",{name:"返回应用详情",exact:true}).click();
    await p.getByRole("button",{name:"卸载",exact:true}).click();
    await p.getByRole("heading",{name:"卸载向导 · Fixture",exact:true}).waitFor();
    await p.getByRole("button",{name:"选择卸载器 EXE",exact:true}).waitFor();
    await p.waitForFunction(()=>document.querySelector("main")?.textContent?.includes("尚无启动记录")&&!Array.from(document.querySelectorAll("button")).find(b=>b.textContent?.trim()==="选择卸载器 EXE")?.disabled);
    assert.ok(await p.getByRole("button",{name:"确认启动卸载器",exact:true}).isDisabled());
    assert.ok(await p.getByRole("button",{name:"选择卸载器 EXE",exact:true}).isEnabled());
    assert.deepEqual((await p.evaluate(()=>window.__workflowCalls)).map(c=>c.cmd),["inventory","managed_list","app_baseline_history","uninstaller_poll"]);
    await p.locator("aside").getByRole("button",{name:"快照与还原",exact:true}).click();
    assert.equal(await p.getByRole("heading",{name:/重置向导/}).count(),0);
  } finally { await p.close(); }
});

test("detail workflow guides are browsable in demo while native actions remain disabled", async () => {
  const p=await pageFor();
  try {
    await p.locator("button.row").first().click();
    await p.getByRole("button",{name:"重置",exact:true}).click();
    await p.getByRole("heading",{name:/重置向导/}).waitFor();
    assert.ok(await p.getByRole("button",{name:"选择已有备份",exact:true}).isDisabled());
    await p.getByRole("button",{name:"返回应用详情",exact:true}).click();
    await p.getByRole("button",{name:"卸载",exact:true}).click();
    await p.getByRole("heading",{name:/卸载向导/}).waitFor();
    assert.ok(await p.getByRole("button",{name:"选择卸载器 EXE",exact:true}).isDisabled());
  } finally {await p.close();}
});

test("application baseline is app-bound and selects verified paths for existing restore preview", async()=>{
  const p=await browser.newPage({viewport:{width:1000,height:700}});
  try{
    await p.addInitScript(()=>{
      window.isTauri=true;
      window.__baselineCalls=[];
      const id="hkcu/64/fixture";
      const row={capture_id:"baseline-1",root_id:"root-1",registration_id:id,app_name:"Fixture",publisher:"Fixture",version:"1",location:"D:\\source",root_display:"D:\\source",vault_display:"D:\\vault",captured_unix:1700000000,manifest_sha256:"a".repeat(64),files:2,bytes:50};
      let history=[];
      const root=(rootId,shared,registration_id=id)=>({root:{id:rootId,registration_id,app_name:"Fixture",root_display:"D:\\source",approved_unix:1699999999,shared},scans:0,files:0,bytes:0,baseline:{created:0,changed:0,missing:0},previous:{created:0,changed:0,missing:0},examples:[]});
      window.__TAURI_INTERNALS__={invoke:async(cmd,args)=>{
        window.__baselineCalls.push({cmd,args});
        if(cmd==="inventory")return{apps:[{name:"Fixture",publisher:"Fixture",version:"1",location:"D:\\source",kib:null,sources:["HKCU/64/fixture"],registration_id:id}],warnings:[]};
        if(cmd==="managed_list")return[root("root-1",false),root("shared",true),root("foreign",false,"hkcu/64/other")];
        if(cmd==="app_baseline_history")return history;
        if(cmd==="app_baseline_capture"){history=[row];return row;}
        if(cmd==="app_baseline_select")return [[row.capture_id,"D:\\vault\\baseline-1",row.files,row.bytes],row.root_display];
        if(cmd==="backup_preview_original")return ["D:\\source",1,1,0,1,[["missing","MissingCandidate"],["extra","ExtraProtected"]],0,[]];
        if(cmd==="backup_reset_bound")return {status:"verified",restored_missing:1,replaced_conflicts:0,protected_extra:1,missing_audit:"D:\\source\\audit",conflict_audit:null,error:null};
        throw Error("unexpected "+cmd);
      }};
    });
    await p.goto(server.resolvedUrls.local[0],{waitUntil:"domcontentloaded",timeout:60000});
    await p.locator("button.row").click();
    await p.getByRole("button",{name:"重置",exact:true}).click();
    await p.getByRole("heading",{name:"应用内容基线",exact:true}).waitFor();
    await p.getByRole("button",{name:"建立应用内容基线",exact:true}).click();
    await p.getByRole("button",{name:"验证并选择此基线还原",exact:true}).click();
    await p.getByText(/已选择应用基线 baseline-1/).waitFor();
    await p.getByText("现有目标目录：D:\\source",{exact:true}).waitFor();
    await p.getByRole("button",{name:"生成原位置预览",exact:true}).click();
    await p.getByText("一致 1 · 缺失候选 1 · 冲突 0 · 受保护额外 1",{exact:true}).waitFor();
    assert.ok(await p.getByRole("button",{name:"只恢复缺失文件",exact:true}).isEnabled());
    assert.ok(await p.getByRole("button",{name:"选择已有备份",exact:true}).isDisabled());
    const calls=await p.evaluate(()=>window.__baselineCalls);
    assert.deepEqual(calls.find(c=>c.cmd==="app_baseline_capture").args,{registrationId:"hkcu/64/fixture",rootId:"root-1"});
    assert.deepEqual(calls.find(c=>c.cmd==="app_baseline_select").args,{registrationId:"hkcu/64/fixture",captureId:"baseline-1"});
    assert.ok(calls.every(c=>!c.cmd.includes("restore_missing")&&!c.cmd.includes("commit_conflict")&&c.cmd!=="backup_reset_bound"));
    await p.getByRole("button",{name:"统一恢复基线文件",exact:true}).click();
    await p.getByRole("heading",{name:"基线文件已核验恢复",exact:true}).waitFor();
    const reset=(await p.evaluate(()=>window.__baselineCalls)).filter(c=>c.cmd==="backup_reset_bound");
    assert.equal(reset.length,1);assert.deepEqual(reset[0].args??{},{});
  }finally{await p.close();}
});


test("registered uninstaller discovery is app-scoped, explicit launch, and post-exit registration check",async()=>{
  const p=await browser.newPage({viewport:{width:1000,height:700}});
  try{
    await p.addInitScript(()=>{
      window.isTauri=true;window.__registeredUninstall=[];
      const id="hkcu/64/fixture",exe=["D:\\fixture\\uninstall.exe",2048,"a".repeat(64)];
      const app={registration_id:id,app_name:"Fixture",version:"1",sources:[id]};
      const base={operation_id:"uninstall-reg",installer_display:exe[0],bytes:exe[1],sha256:exe[2],requested_unix:1700000000,registered_app:app};
      const running={...base,outcome:{Running:{pid:4321,started_unix:1700000001}}};
      const exited={...base,outcome:{Exited:{pid:4321,started_unix:1700000001,finished_unix:1700000002,exit_code:0,succeeded:true}}};
      let launched=false;
      window.__TAURI_INTERNALS__={invoke:async(cmd,args)=>{
        window.__registeredUninstall.push({cmd,args});
        if(cmd==="inventory")return {apps:[{name:"Fixture",publisher:"Vendor",version:"1",location:"D:\\fixture",kib:null,sources:["HKCU/64/fixture"],registration_id:id}],warnings:[]};
        if(cmd==="uninstaller_poll")return launched?[exited,false]:null;
        if(cmd==="uninstaller_choose_registered")return exe;
        if(cmd==="uninstaller_launch_selected"){launched=true;return [running,true];}
        if(cmd==="uninstaller_check_registration")return true;
        if(cmd==="uninstaller_open_windows_settings")return null;
        throw Error("unexpected "+cmd);
      }};
    });
    await p.goto(server.resolvedUrls.local[0],{waitUntil:"domcontentloaded",timeout:60000});
    await p.locator("button.row").click();
    await p.getByRole("button",{name:"卸载",exact:true}).click();
    await p.getByRole("button",{name:"识别登记卸载器",exact:true}).click();
    await p.getByText("来自当前应用登记，经指纹核验；请独立确认来源。",{exact:true}).waitFor();
    assert.equal((await p.evaluate(()=>window.__registeredUninstall)).filter(c=>c.cmd==="uninstaller_launch_selected").length,0);
    await p.getByRole("button",{name:"确认启动卸载器",exact:true}).click();
    await p.getByText(/父进程 PID 4321/).waitFor();
    assert.ok(await p.getByRole("button",{name:"识别登记卸载器",exact:true}).isDisabled());
    await p.getByRole("button",{name:"刷新卸载器状态",exact:true}).click();
    await p.getByRole("button",{name:"检查原卸载登记",exact:true}).click();
    await p.getByText(/原登记键已全部不存在/).waitFor();
    await p.getByRole("button",{name:"打开 Windows 已安装应用",exact:true}).click();
    const calls=await p.evaluate(()=>window.__registeredUninstall);
    assert.deepEqual(calls.find(c=>c.cmd==="uninstaller_choose_registered").args,{registrationId:"hkcu/64/fixture"});
    assert.deepEqual(calls.find(c=>c.cmd==="uninstaller_check_registration").args,{registrationId:"hkcu/64/fixture",operationId:"uninstall-reg"});
    assert.ok(calls.filter(c=>c.cmd.includes("launch_selected")||c.cmd.includes("open_windows_settings")).every(c=>Object.keys(c.args??{}).length===0));
    assert.ok(calls.every(c=>!c.cmd.startsWith("quarantine_")));
  }finally{await p.close();}
});


test("historical uninstall audit reopens residual preview after app disappears and isolates only explicit indices",async()=>{
  const p=await browser.newPage({viewport:{width:1000,height:700}});
  try{
    await p.addInitScript(()=>{
      window.isTauri=true;window.__residualCalls=[];
      const app={registration_id:"hkcu/64/fixture",app_name:"Removed Fixture",version:"1",publisher:"Vendor",location:"D:\\fixture",sources:["hkcu/64/fixture"]};
      const audit={operation_id:"uninstall-1",installer_display:"D:\\fixture\\uninstall.exe",bytes:2048,sha256:"a".repeat(64),requested_unix:1700000000,registered_app:app,outcome:{Exited:{pid:12,started_unix:1700000001,finished_unix:1700000002,exit_code:0,succeeded:true}}};
      const baseline={capture_id:"baseline-1",root_id:"root-1",registration_id:app.registration_id,app_name:app.app_name,publisher:app.publisher,location:app.location,version:app.version,root_display:"D:\\fixture",vault_display:"D:\\backup",captured_unix:1699999999,manifest_sha256:"a".repeat(64),files:4,bytes:50};
      window.__TAURI_INTERNALS__={invoke:async(cmd,args)=>{
        window.__residualCalls.push({cmd,args});
        if(cmd==="inventory")return{apps:[],warnings:[]};
        if(cmd==="audit_overview")return [[],[],[audit]];
        if(cmd==="uninstaller_poll")return [audit,false];
        if(cmd==="uninstaller_residual_baselines")return [baseline];
        if(cmd==="uninstaller_residual_preview")return {operation_id:audit.operation_id,capture_id:baseline.capture_id,root_display:baseline.root_display,matching_total:2,missing:1,protected_changes:1,not_previewed:0,candidates:[["known-a",20],["known-b",30]]};
        if(cmd==="uninstaller_residual_apply")return [1,"D:\\recycle\\payload"];
        throw Error("unexpected "+cmd);
      }};
    });
    await p.goto(server.resolvedUrls.local[0],{waitUntil:"domcontentloaded",timeout:60000});
    await p.locator("aside").getByRole("button",{name:"操作日志",exact:true}).click();
    await p.getByRole("button",{name:"查看应用残留",exact:true}).click();
    await p.getByRole("heading",{name:"应用关联残留 · 历史审计",exact:true}).waitFor();
    await p.getByRole("button",{name:"核验并预览关联残留",exact:true}).click();
    await p.getByRole("checkbox",{name:/known-a/}).waitFor();
    assert.ok(await p.getByRole("button",{name:"确认隔离所选应用残留",exact:true}).isDisabled());
    await p.getByRole("checkbox",{name:/known-b/}).check();
    await p.getByRole("button",{name:"确认隔离所选应用残留",exact:true}).click();
    await p.getByText(/已隔离 1 个明确选择的文件/).waitFor();
    const calls=await p.evaluate(()=>window.__residualCalls);
    assert.deepEqual(calls.find(c=>c.cmd==="uninstaller_residual_baselines").args,{operationId:"uninstall-1"});
    assert.deepEqual(calls.find(c=>c.cmd==="uninstaller_residual_preview").args,{operationId:"uninstall-1",captureId:"baseline-1"});
    assert.deepEqual(calls.find(c=>c.cmd==="uninstaller_residual_apply").args,{indices:[1]});
  }finally{await p.close();}
});


test("MSI registered selection displays product code, invokes only fixed backend launch and blocks residual on reboot pending",async()=>{
  const p=await browser.newPage({viewport:{width:1000,height:700}});
  try{
    await p.addInitScript(()=>{
      window.isTauri=true;window.__msiCalls=[];
      const code="{A1234567-1234-ABCD-1111-123456789ABC}",id="hklm/64/"+code.toLowerCase();
      const exe=["C:\\Windows\\System32\\msiexec.exe",2048,"a".repeat(64),code];
      const app={registration_id:id,app_name:"MSI Fixture",version:"1",publisher:"Vendor",location:"",sources:[id],msi_product_code:code};
      const base={operation_id:"msi-fixture",installer_display:exe[0],bytes:exe[1],sha256:exe[2],requested_unix:1700000000,registered_app:app};
      const running={...base,outcome:{Running:{pid:123,started_unix:1700000001}}};
      const ended={...base,outcome:{Exited:{pid:123,started_unix:1700000001,finished_unix:1700000002,exit_code:3010,succeeded:false}}};
      let launched=false;
      window.__TAURI_INTERNALS__={invoke:async(cmd,args)=>{
        window.__msiCalls.push({cmd,args});
        if(cmd==="inventory")return {apps:[{name:"MSI Fixture",publisher:"Vendor",version:"1",location:"",kib:null,sources:["HKLM/64/"+code],registration_id:id}],warnings:[]};
        if(cmd==="uninstaller_poll")return launched?[ended,false]:null;
        if(cmd==="uninstaller_choose_registered")return exe;
        if(cmd==="uninstaller_launch_selected"){launched=true;return [running,true];}
        if(cmd==="uninstaller_check_registration")return true;
        throw Error("unexpected "+cmd);
      }};
    });
    await p.goto(server.resolvedUrls.local[0],{waitUntil:"domcontentloaded",timeout:60000});
    await p.locator("button.row").click();await p.getByRole("button",{name:"卸载",exact:true}).click();
    await p.getByRole("button",{name:"识别登记卸载器",exact:true}).click();
    await p.getByText(/Windows Installer 产品：\{A1234567-1234-ABCD-1111-123456789ABC\}/).waitFor();
    await p.getByRole("button",{name:"确认启动卸载器",exact:true}).click();
    await p.getByText(/父进程 PID 123/).waitFor();
    await p.getByRole("button",{name:"刷新卸载器状态",exact:true}).click();
    await p.getByText(/MSI 需要重启后完成/).waitFor();
    await p.getByRole("button",{name:"检查原卸载登记",exact:true}).click();
    await p.getByText(/原登记键已全部不存在/).waitFor();
    assert.equal(await p.getByRole("button",{name:"查看关联残留基线",exact:true}).count(),0);
    const calls=await p.evaluate(()=>window.__msiCalls);
    assert.deepEqual(calls.find(c=>c.cmd==="uninstaller_launch_selected").args??{},{});
  }finally{await p.close();}
});


test("application runtime probe is explicit, path-scoped and never sends process commands",async()=>{
  const p=await browser.newPage({viewport:{width:1000,height:700}});
  try{
    await p.addInitScript(()=>{
      window.isTauri=true;window.__runtimeCalls=[];
      window.__TAURI_INTERNALS__={invoke:async(cmd,args)=>{
        window.__runtimeCalls.push({cmd,args});
        if(cmd==="inventory")return{apps:[{name:"Fixture",publisher:"Vendor",version:"1",location:"D:\\fixture",kib:null,sources:["HKCU/64/fixture"],registration_id:"hkcu/64/fixture"}],warnings:[]};
        if(cmd==="app_task_clues")return{supported:true,root_display:"D:\\fixture",matches:[{name:"\\Fixture\\FixtureTask",image:"D:\\fixture\\worker.exe"}],matched_total:1,scanned:80,folders:10,unavailable:12,truncated:false,reason:null};
        if(cmd==="app_service_clues")return{supported:true,root_display:"D:\\fixture",matches:[{name:"FixtureService",image:"D:\\fixture\\worker.exe",start_type:3,shared_process:false}],matched_total:1,scanned:80,unavailable:12,truncated:false,reason:null};
        if(cmd==="app_runtime_probe")return{supported:true,root_display:"D:\\fixture",matches:[{pid:123,parent_pid:99,image:"D:\\fixture\\worker.exe"}],matched_total:1,scanned:100,unavailable:9,truncated:false,reason:null};
        throw Error("unexpected "+cmd);
      }};
    });
    await p.goto(server.resolvedUrls.local[0],{waitUntil:"domcontentloaded",timeout:60000});
    await p.locator("button.row").click();
    assert.deepEqual((await p.evaluate(()=>window.__runtimeCalls)).map(c=>c.cmd),["inventory"]);
    await p.getByRole("button",{name:"检查运行状态",exact:true}).click();
    await p.getByText(/发现 1 个安装路径范围内的运行进程/).waitFor();
    await p.getByText(/PID 123/).waitFor();
    const calls=await p.evaluate(()=>window.__runtimeCalls);
    assert.deepEqual(calls.find(c=>c.cmd==="app_runtime_probe").args,{registrationId:"hkcu/64/fixture"});
    assert.ok(calls.every(c=>!c.cmd.includes("kill")&&!c.cmd.includes("terminate")));
    assert.equal(calls.filter(c=>c.cmd==="app_service_clues").length,0);
    await p.getByRole("button",{name:"检查关联服务登记",exact:true}).click();
    await p.getByText(/FixtureService · 按需/).waitFor();
    await p.getByText(/发现 1 项服务路径线索/).waitFor();
    const serviceCalls=await p.evaluate(()=>window.__runtimeCalls);
    assert.deepEqual(serviceCalls.filter(c=>c.cmd==="app_service_clues").map(c=>c.args),[{registrationId:"hkcu/64/fixture"}]);
    assert.ok(serviceCalls.every(c=>!c.cmd.includes("delete")&&!c.cmd.includes("disable")&&!c.cmd.includes("stop")));
    assert.equal(serviceCalls.filter(c=>c.cmd==="app_task_clues").length,0);
    await p.getByRole("button",{name:"检查关联计划任务",exact:true}).click();
    await p.getByText(/FixtureTask · 保护/).waitFor();
    await p.getByText(/发现 1 项计划任务路径线索/).waitFor();
    const taskCalls=await p.evaluate(()=>window.__runtimeCalls);
    assert.deepEqual(taskCalls.filter(c=>c.cmd==="app_task_clues").map(c=>c.args),[{registrationId:"hkcu/64/fixture"}]);
    assert.ok(taskCalls.every(c=>!c.cmd.includes("delete")&&!c.cmd.includes("disable")&&!c.cmd.includes("stop")));
  }finally{await p.close();}
});


test("managed automatic runtime observation has explicit start, persistent history and stop, with root ID only",async()=>{
  const p=await browser.newPage({viewport:{width:1000,height:700}});
  try{
    await p.addInitScript(()=>{
      window.isTauri=true;window.__runtimeWatchCalls=[];
      const root={id:"root-1",registration_id:"hkcu/64/fixture",app_name:"Fixture",root_display:"D:\\fixture",approved_unix:1700000000,shared:false};
      const zero={created:0,changed:0,missing:0};
      const row={root,scans:0,last_unix:null,files:0,bytes:0,baseline:zero,previous:zero,examples:[]};
      const initial={session_id:"watch-1",registration_id:root.registration_id,root_id:root.id,app_name:root.app_name,root_display:root.root_display,
        started_unix:1700000000,deadline_unix:1700000900,last_unix:1700000000,finished_unix:null,scans:1,files:1,bytes:20,baseline:zero,previous:zero,examples:[],status:"running",reason:null};
      let session=null;
      window.__TAURI_INTERNALS__={invoke:async(cmd,args)=>{
        window.__runtimeWatchCalls.push({cmd,args});
        if(cmd==="inventory")return{apps:[{name:"Fixture",publisher:"Vendor",version:"1",location:"D:\\fixture",kib:null,sources:["HKCU/64/fixture"],registration_id:root.registration_id}],warnings:[]};
        if(cmd==="managed_list")return[row];
        if(cmd==="managed_runtime_status")return{active_id:session?.status==="running"?session.session_id:null,stopping:false,history:session?[session]:[]};
        if(cmd==="managed_runtime_start"){session=initial;return session;}
        if(cmd==="managed_runtime_stop"){session={...session,status:"stopped",finished_unix:1700000012,scans:2,baseline:{created:1,changed:0,missing:0},last_unix:1700000010};return true;}
        if(cmd==="managed_runtime_forget"){session=null;return true;}
        throw Error("unexpected "+cmd);
      }};
    });
    await p.goto(server.resolvedUrls.local[0],{waitUntil:"domcontentloaded",timeout:60000});
    await p.locator("aside").getByRole("button",{name:"资源追踪",exact:true}).click();
    await p.getByRole("button",{name:"开始15分钟自动观察",exact:true}).click();
    await p.getByText(/本次后台观察：watch-1/).waitFor();
    assert.ok(await p.getByRole("button",{name:"开始15分钟自动观察",exact:true}).isDisabled());
    await p.locator("aside").getByRole("button",{name:"全部应用",exact:true}).click();
    await p.locator("aside").getByRole("button",{name:"资源追踪",exact:true}).click();
    await p.getByText(/本次后台观察：watch-1/).waitFor();
    assert.equal((await p.evaluate(()=>window.__runtimeWatchCalls)).filter(c=>c.cmd==="managed_runtime_stop").length,0);
    await p.getByRole("button",{name:"结束自动观察",exact:true}).click();
    await p.getByText(/手动结束 · 2 次/).waitFor();
    await p.getByText(/相对此次起点：新增 1/).waitFor();
    const calls=await p.evaluate(()=>window.__runtimeWatchCalls);
    assert.deepEqual(calls.find(c=>c.cmd==="managed_runtime_start").args,{rootId:"root-1"});
    assert.deepEqual(calls.find(c=>c.cmd==="managed_runtime_stop").args??{},{});
    await p.getByRole("button",{name:"删除本次观察历史",exact:true}).click();
    await p.getByText("尚无自动观察记录。请在下方的关联目录启动。",{exact:true}).waitFor();
    assert.deepEqual((await p.evaluate(()=>window.__runtimeWatchCalls)).find(c=>c.cmd==="managed_runtime_forget").args,{sessionId:"watch-1"});
  }finally{await p.close();}
});


test("expired interrupted watch requires explicit native finalization and preserves history",async()=>{
  const p=await browser.newPage({viewport:{width:1000,height:700}});
  try{
    await p.addInitScript(()=>{
      window.isTauri=true;window.__interruptedCalls=[];
      const zero={created:0,changed:0,missing:0};
      let cancelled=true;
      let session={session_id:"watch-crash",registration_id:"hkcu/64/fixture",root_id:"root-1",app_name:"Fixture",root_display:"D:\\fixture",started_unix:1700000000,deadline_unix:1700000900,last_unix:1700000010,finished_unix:null,scans:2,files:1,bytes:20,baseline:{created:1,changed:0,missing:0},previous:zero,examples:[],status:"running",reason:null};
      window.__TAURI_INTERNALS__={invoke:async(cmd,args)=>{
        window.__interruptedCalls.push({cmd,args});
        if(cmd==="inventory")return{apps:[],warnings:[]};
        if(cmd==="managed_list")return[];
        if(cmd==="managed_runtime_status")return{active_id:null,stopping:false,history:[session]};
        if(cmd==="managed_runtime_finalize_interrupted"){
          if(cancelled){cancelled=false;return false;}
          session={...session,status:"failed",finished_unix:1700001000,reason:"中断，保留最后记录"};return true;
        }
        throw Error("unexpected "+cmd);
      }};
    });
    await p.goto(server.resolvedUrls.local[0],{waitUntil:"domcontentloaded",timeout:60000});
    await p.locator("aside").getByRole("button",{name:"资源追踪",exact:true}).click();
    const finalize=p.getByRole("button",{name:"结案已过期的中断观察（保留记录）",exact:true});
    await finalize.waitFor();
    assert.equal(await p.getByRole("button",{name:"删除本次观察历史",exact:true}).count(),0);
    assert.equal((await p.evaluate(()=>window.__interruptedCalls)).filter(c=>c.cmd==="managed_runtime_finalize_interrupted").length,0);
    await finalize.click();
    await finalize.waitFor();
    assert.equal(await p.getByRole("button",{name:"删除本次观察历史",exact:true}).count(),0);
    await finalize.click();
    await p.getByText(/异常停止 · 2 次/).waitFor();
    await p.getByText(/相对此次起点：新增 1/).waitFor();
    assert.ok(await p.getByRole("button",{name:"删除本次观察历史",exact:true}).isVisible());
    const calls=await p.evaluate(()=>window.__interruptedCalls);
    assert.deepEqual(calls.filter(c=>c.cmd==="managed_runtime_finalize_interrupted").map(c=>c.args),[{sessionId:"watch-crash"},{sessionId:"watch-crash"}]);
    assert.equal(calls.filter(c=>c.cmd==="managed_runtime_forget").length,0);
  }finally{await p.close();}
});


test("completed install candidate association passes only evidence IDs and consumes preview",async()=>{
  const p=await browser.newPage({viewport:{width:1000,height:700}});
  try{
    await p.addInitScript(()=>{
      window.isTauri=true;window.__installCandidateCalls=[];
      const history=[{operation_id:"install-history",registration_id:null,root_display:"D:\\fixture",status:"completed",started_unix:1700000000,finished_unix:1700000020,created:2,metadata_changed:1,missing:0,reason:null}];
      const candidate={registration_id:"hkcu/64/new-app",sources:["hkcu/64/new-app"],name:"New Fixture",publisher:"Fixture Vendor",version:"1",location:"D:\\fixture"};
      let cancel=true,associated=false;
      const app={name:candidate.name,publisher:candidate.publisher,version:candidate.version,location:candidate.location,kib:null,sources:candidate.sources,registration_id:candidate.registration_id};
      const zero={created:0,changed:0,missing:0};
      const row=(id,path)=>({root:{id,registration_id:candidate.registration_id,app_name:candidate.name,root_display:path,approved_unix:1700000030,shared:false},scans:0,last_unix:null,files:0,bytes:0,baseline:zero,previous:zero,examples:[]});
      window.__TAURI_INTERNALS__={invoke:async(cmd,args)=>{
        window.__installCandidateCalls.push({cmd,args});
        if(cmd==="inventory")return{apps:associated?[app]:[],warnings:[]};
        if(cmd==="managed_list")return window.__missingInstallRoot?[row("other-first","D:\\other")]:[row("other-first","D:\\other"),row("root-1","D:\\fixture")];
        if(cmd==="app_baseline_history")return[];
        if(cmd==="observation_active")return null;
        if(cmd==="observation_history")return history;
        if(cmd==="registration_install_candidates")return[candidate];
        if(cmd==="registration_attach_install_candidate"){
          if(cancel){cancel=false;return null;}
          associated=true;return {id:"root-1",registration_id:candidate.registration_id,app_name:candidate.name,root_display:history[0].root_display,approved_unix:1700000030,shared:false};
        }
        throw Error("unexpected "+cmd);
      }};
    });
    await p.goto(server.resolvedUrls.local[0],{waitUntil:"domcontentloaded",timeout:60000});
    await p.locator("aside").getByRole("button",{name:"托管安装",exact:true}).click();
    const list=p.getByRole("button",{name:"查找新增登记候选",exact:true});await list.waitFor();
    assert.equal((await p.evaluate(()=>window.__installCandidateCalls)).filter(c=>c.cmd.includes("registration_install_candidates")).length,0);
    await list.click();await p.getByText("New Fixture 1",{exact:true}).waitFor();
    const attach=p.getByRole("button",{name:"关联原观察目录",exact:true});
    await attach.click();await p.getByText(/已取消关联/).waitFor();assert.equal(await attach.count(),0);
    await list.click();await attach.click();await p.getByText(/已建立应用目录关联/).waitFor();
    const calls=await p.evaluate(()=>window.__installCandidateCalls);
    assert.deepEqual(calls.filter(c=>c.cmd==="registration_install_candidates").map(c=>c.args),[{operationId:"install-history"},{operationId:"install-history"}]);
    assert.deepEqual(calls.filter(c=>c.cmd==="registration_attach_install_candidate").map(c=>c.args),[{operationId:"install-history",registrationId:"hkcu/64/new-app"},{operationId:"install-history",registrationId:"hkcu/64/new-app"}]);
    await p.getByRole("button",{name:"前往建立安装后内容基线",exact:true}).click();
    await p.getByText("安装后内容基线向导 · New Fixture",{exact:true}).waitFor();
    const select=p.locator("select").filter({has:p.locator('option[value="root-1"]')});
    await select.locator('option[value="root-1"]').waitFor({state:"attached"});
    assert.equal(await select.inputValue(),"root-1");
    assert.ok(await p.getByRole("button",{name:"建立应用内容基线",exact:true}).isEnabled());
    assert.equal((await p.evaluate(()=>window.__installCandidateCalls)).filter(c=>c.cmd==="app_baseline_capture").length,0);
    await p.evaluate(()=>{window.__missingInstallRoot=true;});
    await p.getByRole("button",{name:"刷新基线",exact:true}).click();
    await p.getByText(/刚关联的目录不再可用于内容基线/).waitFor();
    assert.ok(await p.getByRole("button",{name:"建立应用内容基线",exact:true}).isDisabled());
  }finally{await p.close();}
});

test("app detail reads only explicit selected application resource summaries and never scans or leaks a previous app",async()=>{
  const p=await browser.newPage({viewport:{width:1000,height:700}});
  try{
    await p.addInitScript(()=>{
      window.isTauri=true;window.__detailCalls=[];
      const app=(name,id)=>({name,publisher:"Vendor",version:"1",location:"D:\\fixture-"+name,kib:null,sources:["HKCU/64/"+id],registration_id:"hkcu/64/"+id});
      const zero={created:0,changed:0,missing:0};
      const row=(id,path,shared,scans)=>({root:{id:"root-"+id,registration_id:"hkcu/64/"+id,app_name:id,root_display:path,approved_unix:1700000000,shared},scans,last_unix:scans?1700000010:null,actual_root:scans?"E:\\actual":null,files:scans?2:0,bytes:scans?12345:0,baseline:scans?{created:1,changed:0,missing:0}:zero,previous:zero,examples:[]});
      window.__TAURI_INTERNALS__={invoke:async(cmd,args)=>{
        window.__detailCalls.push({cmd,args});
        if(cmd==="inventory")return{apps:[app("Fixture A","a"),app("Fixture B","b")],warnings:[]};
        if(cmd==="managed_app_resources"&&args.registrationId==="hkcu/64/a")return [row("a","D:\\root-A",true,1),row("b","D:\\wrong-B",false,0)];
        if(cmd==="managed_app_resources"&&args.registrationId==="hkcu/64/b")return [row("b","D:\\root-B",false,0)];
        throw Error("unexpected "+cmd);
      }};
    });
    await p.goto(server.resolvedUrls.local[0],{waitUntil:"domcontentloaded",timeout:60000});
    await p.locator("button.row").filter({hasText:"Fixture A"}).click();
    assert.deepEqual((await p.evaluate(()=>window.__detailCalls)).map(x=>x.cmd),["inventory"]);
    await p.getByRole("button",{name:"读取关联资源",exact:true}).click();
    await p.getByText("D:\\root-A",{exact:true}).waitFor();
    await p.getByText(/共享目录线索/).waitFor();
    await p.getByText(/E:\\actual/).waitFor();
    await p.getByText(/2 个文件/).waitFor();
    assert.equal(await p.getByText("D:\\wrong-B",{exact:true}).count(),0);
    await p.locator(".back").click();
    await p.locator("button.row").filter({hasText:"Fixture B"}).click();
    assert.equal(await p.getByText("D:\\root-A",{exact:true}).count(),0);
    await p.getByRole("button",{name:"读取关联资源",exact:true}).click();
    await p.getByText("D:\\root-B",{exact:true}).waitFor();
    await p.getByText(/尚未观察，文件数及占用未知/).waitFor();
    assert.deepEqual((await p.evaluate(()=>window.__detailCalls)).filter(x=>x.cmd!=="inventory"),[
      {cmd:"managed_app_resources",args:{registrationId:"hkcu/64/a"}},
      {cmd:"managed_app_resources",args:{registrationId:"hkcu/64/b"}}
    ]);
  }finally{await p.close();}
});
