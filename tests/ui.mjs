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
  await p.goto(server.resolvedUrls.local[0]);
  return p;
}
test("demo list, filtering, protection and preview", async () => {
  const p = await pageFor();
  await p.getByText(/演示数据/).waitFor();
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
