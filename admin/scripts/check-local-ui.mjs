import { stdio } from "./check-local-features.mjs";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { preview } from "vite";
import { join } from "node:path";
import { mkdirSync, writeFileSync } from "node:fs";

export async function checkUI(server, login, request, root) {
  const { frame } = request;
  const vite = await preview({ mode: "desktop", preview: { host: "127.0.0.1", port: 0, open: false } });
  const browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE || undefined });
  const tab = await browser.newPage({ viewport: { width: 1366, height: 768 } });
  tab.setDefaultTimeout(16000);
  const errors = [];
  const paths = [];
  const second = join(root, "本机第二个目录");
  mkdirSync(second);
  writeFileSync(join(second, "sample.csv"), "total\n15\n28\n");
  tab.on("pageerror", error => errors.push(String(error)));
  try {
    await tab.exposeFunction("localAction", async (name, args) => {
      if (name === "workspace_open") {
        assert.equal(args.server, server);
        assert.equal(args.token, login.token);
        return "current";
      }
      assert.equal(args.session, "current");
      if (name === "workspace_project") return frame({ op: "project", action: args.action, bot_id: args.botId, path: second, access: args.access, scope:args.scope, temporary:args.temporary });
      return frame(args.frame);
    });
    await tab.exposeFunction("remoteRequest", async ({url,method,headers}, bytes) => {
      const path = new URL(url);
      assert.equal(path.origin, server);
      paths.push(path.pathname);
      const response = await fetch(url, { method, headers: Object.fromEntries(headers), body: bytes.length ? Buffer.from(bytes) : undefined });
      return { status: response.status, url, headers: [...response.headers], data: [...new Uint8Array(await response.arrayBuffer())] };
    });
    await tab.addInitScript(({server,token}) => {
      localStorage.setItem("wency.desktop.server", server);
      localStorage.setItem("wency.desktop.session", server);
      const requests = new Map();
      let id = 0;
      window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
      window.__TAURI_INTERNALS__ = {
        transformCallback: () => ++id,
        unregisterCallback: () => {},
        async invoke(cmd,args,options) {
          if (cmd === "read_session") return token;
          if (cmd === "prepare_server" || cmd === "write_session" || cmd === "set_tray_locale" || cmd.startsWith("plugin:notification|")) return;
          if (cmd.startsWith("plugin:event|")) return ++id;
          if (cmd.startsWith("workspace_")) return window.localAction(cmd,args);
          if (cmd === "plugin:http|fetch") {
            const config = JSON.parse(decodeURIComponent(options.headers["client-config"]));
            requests.set(++id, { config, bytes: Array.from(args) });
            return id;
          }
          if (cmd === "plugin:http|fetch_send") {
            const { config, bytes } = requests.get(args.rid);
            requests.delete(args.rid);
            const { data, ...rest } = await window.remoteRequest(config,bytes);
            requests.set(++id,data);
            return { ...rest, rid: id };
          }
          if (cmd === "plugin:http|fetch_read_body") {
            const data = requests.get(args.rid);
            requests.delete(args.rid);
            return data ? [...data,0] : [1];
          }
          if (cmd.includes("cancel")) return;
          throw Error(cmd);
        },
      };
    }, {server,token:login.token});
    const base = "http://127.0.0.1:"+vite.httpServer.address().port;
    await tab.goto(base);
    const input=tab.getByRole("textbox",{name:"任务内容"});
    await input.waitFor();
    const details=tab.getByRole("complementary",{name:/^(助手详情|Assistant details)$/});
    const showDetails=tab.getByRole("button",{name:/^(查看助手详情|View assistant details)$/});
    const checkDetails=async()=>{
      await showDetails.click();
      await details.getByRole("link",{name:/编辑助手与头像|Edit assistant and avatar/}).waitFor();
      await details.locator(".ws-detail-value").waitFor();
      assert.doesNotMatch(await details.innerText(),/工作文件夹|默认工作区|文件夹权限|文件访问权限|授权期限|project ·|Working folder|Default workspace|Folder permissions|File access|Access duration/i);
      assert.ok(await details.evaluate(el=>el.scrollWidth<=el.clientWidth && el.scrollHeight<=el.clientHeight));
    };
    const closeDetails=async()=>{
      await details.getByRole("button",{name:/^(关闭详情|Close details)$/}).click();
      await showDetails.and(tab.locator(":focus")).waitFor();
      await details.waitFor({state:"hidden"});
    };
    const project=tab.locator(".ws-folder-chip").getByText("project · 可修改副本");
    await project.waitFor();
    await checkDetails();
    await closeDetails();
    const openFolders=async()=>{
      await tab.getByRole("button",{name:"添加与工具"}).click();
      await tab.getByRole("button",{name:"工作文件夹",exact:true}).click();
    };
    const folders=tab.getByRole("dialog",{name:"工作文件夹"});
    await input.fill("切换后保留草稿");
    await openFolders();
    const remove=folders.getByRole("button",{name:"移除副本",exact:true});
    await remove.click();
    const confirm=tab.getByRole("dialog",{name:"移除「project」？"});
    await confirm.waitFor();
    await tab.keyboard.press("Escape");
    await confirm.waitFor({state:"hidden"});
    await remove.and(tab.locator(":focus")).waitFor();
    await folders.getByText("project · 可修改副本").waitFor();
    await folders.getByRole("button",{name:"添加文件夹"}).click();
    assert.equal(await folders.getByLabel("授权期限").inputValue(),"session");
    assert.equal(await folders.getByLabel("文件夹权限").inputValue(),"read");
    await folders.getByRole("button",{name:"选择文件夹"}).click();
    await tab.getByRole("button",{name:/本机第二个目录 · 只读副本 · 临时/}).waitFor();
    assert.equal(await input.inputValue(),"切换后保留草稿");
    await openFolders();
    await folders.getByRole("button",{name:"切回默认"}).click();
    await tab.locator(".ws-folder-chip").waitFor({state:"hidden"});
    await checkDetails();
    await closeDetails();
    await openFolders();
    await folders.getByRole("region",{name:"project"}).getByRole("button",{name:"切换"}).click();
    await project.waitFor();
    await input.fill("/echo 本机界面验证");
    await input.dispatchEvent("keydown",{key:"Enter",isComposing:true});
    assert.equal(await input.inputValue(),"/echo 本机界面验证");
    await input.press("Enter");
    await tab.getByText("本机界面验证",{exact:true}).first().waitFor();
    await tab.reload();
    await tab.getByText("本机界面验证",{exact:true}).first().waitFor();
    assert.ok(!paths.some(p=>/^\/v1\/(turns|conversations|projects|files|bots|teams|jobs|memories)(\/|$)/.test(p)));
    assert.ok(await tab.evaluate(()=>document.documentElement.scrollWidth<=innerWidth));
    assert.deepEqual(errors,[]);
    await tab.getByRole("button",{name:"发送",exact:true}).waitFor();
    await tab.getByText("等待服务响应",{exact:true}).waitFor({state:"hidden"});
    await project.waitFor();
    await checkDetails();
    assert.equal(await tab.getByText("本机界面验证",{exact:true}).count(),1);
    await tab.waitForFunction(() => {
      const panel = document.querySelector(".ws-details");
      const button = document.querySelector(".ws-bot-pill");
      const name = panel?.querySelector(".ws-details-identity h2");
      return panel && button && getComputedStyle(panel).opacity === "1" &&
        (!name || getComputedStyle(name).opacity === "1") &&
        button.getBoundingClientRect().right <= panel.getBoundingClientRect().left;
    });
    await tab.screenshot({path:join(root,"workspace.png"),animations:"disabled"});
    await closeDetails();
    await project.click();
    await folders.getByRole("button",{name:"写回项目",exact:true}).waitFor();
    await tab.keyboard.press("Escape");
    await folders.waitFor({state:"hidden"});
    await tab.evaluate(()=>localStorage.setItem("wency.locale","en-US"));
    await tab.reload();
    await tab.locator(".ws-folder-chip").getByText("project · Editable copy").waitFor();
    await checkDetails();
    await closeDetails();
    await tab.evaluate(()=>localStorage.setItem("wency.locale","zh-CN"));
    await tab.reload();
    await tab.getByRole("link",{name:"MCP", exact:true}).click();
    const empty = tab.getByText("尚未添加 MCP 服务",{exact:true});
    await empty.waitFor();
    assert.equal(await tab.getByRole("heading",{name:"MCP",level:1,exact:true}).count(),1);
    assert.equal(await tab.getByRole("article").count(),0);
    assert.equal(await tab.getByRole("navigation",{name:"MCP 管理"}).count(),0);
    const add = tab.getByRole("button",{name:"添加服务",exact:true});
    const dialog = tab.getByRole("dialog",{name:"添加 MCP 服务"});
    await add.click();
    await dialog.getByRole("textbox").fill(JSON.stringify({name:"CSV 统计",command:"wency-mcp",args:["csv"]}));
    await dialog.getByRole("button",{name:"解析配置"}).click();
    await dialog.getByRole("button",{name:"添加并连接"}).click();
    const csv = tab.getByRole("article",{name:"CSV 统计"});
    await csv.getByText("已连接 · 1 个工具").waitFor();
    assert.equal(new URL(tab.url()).search,"");
    assert.equal((await request("mcp/servers")).length,1);
    const search = tab.getByRole("searchbox",{name:"搜索 MCP"});
    await search.click();
    await search.fill("未匹配");
    await tab.getByText("未找到匹配的 MCP 服务").waitFor();
    await search.clear();
    const ime = await tab.context().newCDPSession(tab);
    await ime.send("Input.imeSetComposition",{text:"tongji",selectionStart:6,selectionEnd:6});
    await search.dispatchEvent("keydown",{key:"Enter",isComposing:true});
    await ime.send("Input.insertText",{text:"统计"});
    await ime.detach();
    assert.equal(await search.inputValue(),"统计");
    assert.ok(await search.evaluate(el=>el===document.activeElement));
    await csv.getByText("已连接 · 1 个工具").waitFor();
    await csv.getByText("查看工具").click();
    await csv.getByText("csv_summary").waitFor();
    await csv.getByRole("button",{name:"停用"}).click();
    await csv.getByText("已停用").waitFor();
    await csv.getByRole("button",{name:"启用"}).click();
    await csv.getByText("已连接 · 1 个工具").waitFor();
    await tab.reload();
    await csv.getByText("已连接 · 1 个工具").waitFor();
    await tab.goto(base+"/mcp?tab=installed");
    await csv.getByText("已连接 · 1 个工具").waitFor();
    await tab.goto(base+"/connections?type=services");
    await tab.getByRole("region",{name:"已连接服务"}).getByText("已连接 · 1 个工具").waitFor();
    const tool = (await request("mcp/tools")).find(t=>t.name==="csv_summary");
    assert.ok(tool?.exposed_name);
    await tab.getByRole("link",{name:"与「默认助手」开始新对话"}).click();
    await input.fill("/tool-call "+tool.exposed_name+" "+JSON.stringify({csv:"amount\n12\n27\n45",column:"amount"}));
    await input.press("Enter");
    const approval = tab.locator(".ws-pending-action");
    await tab.getByText(/工具已执行完成。结果片段：.*84/).first().waitFor();
    await tab.getByRole("button",{name:"发送",exact:true}).waitFor();
    assert.equal(await approval.count(),0);
    assert.equal((await request("approvals?status=pending")).length,0);
    const message = tab.getByRole("textbox",{name:"消息内容"});
    const service = await request("mcp/servers", { name:"本机测试工具", command:"/bin/sh", args:["-c",stdio,"local-fixture",second], enabled:true });
    const sample = (await request("mcp/servers/"+service.id+"/refresh",{})).tools.find(t=>t.name==="sample");
    assert.ok(sample?.exposed_name);
    await message.fill("/tool-call "+sample.exposed_name+" "+JSON.stringify({tag:"local-stdio",action:"delete"}));
    await message.press("Enter");
    await approval.getByRole("heading",{name:"确认调用 MCP 工具「sample」"}).waitFor();
    await approval.getByText("服务「本机测试工具」 · 本机").waitFor();
    await approval.getByText("外部工具的参数涉及写入、发送、删除、脚本或敏感信息。",{exact:true}).first().waitFor();
    await approval.locator(".ws-operation").getByText("delete",{exact:true}).waitFor();
    await approval.getByText("工具标识与审批依据").click();
    await approval.getByText(sample.exposed_name,{exact:true}).waitFor();
    await approval.getByRole("button",{name:"允许一次"}).click();
    await tab.locator(".ws-tool-result summary").filter({hasText:"调用 MCP 工具「sample」"}).filter({hasText:"已批准"}).waitFor();
    await tab.getByRole("button",{name:"发送",exact:true}).waitFor();
    const removed = await frame({method:"DELETE",path:"/v1/mcp/servers/"+service.id,data:""});
    assert.equal(removed.status,204);
    await tab.getByRole("link",{name:"MCP",exact:true}).click();
    await csv.getByText("已连接 · 1 个工具").waitFor();
    await add.click();
    await dialog.getByRole("textbox").fill("{");
    await dialog.getByRole("button",{name:"解析配置"}).click();
    await dialog.getByText(/JSON 格式有误/).waitFor();
    await dialog.getByRole("button",{name:"手动配置"}).click();
    await dialog.getByLabel("连接方式").selectOption("stdio");
    await dialog.getByLabel("启动命令").waitFor();
    await tab.keyboard.press("Escape");
    await dialog.waitFor({state:"hidden"});
    assert.ok(await add.evaluate(el=>el===document.activeElement));
    await csv.getByRole("button",{name:"卸载"}).click();
    await tab.keyboard.press("Escape");
    await csv.getByRole("button",{name:"卸载"}).click();
    await tab.getByRole("dialog").getByRole("button",{name:"卸载"}).click();
    await empty.waitFor();
    assert.equal((await request("mcp/servers")).length,0);
    assert.ok(!paths.some(p=>p.startsWith("/v1/mcp")));
    assert.ok(await tab.evaluate(()=>document.documentElement.scrollWidth<=innerWidth));
    assert.deepEqual(errors,[]);
    console.log("通过 1366 × 768 目录切换与重开、MCP 空列表、配置导入、中文搜索、旧链接、停启与卸载、普通统计免审批、风险参数单次确认、错误恢复、私有请求隔离");
  } catch(e) {
    console.error(errors,paths.slice(-12),(await tab.locator("body").innerText()).slice(-450));
    await tab.screenshot({path:join(root,"failed.png")});
    throw e;
  } finally {
    await browser.close();
    await new Promise(resolve=>vite.httpServer.close(resolve));
  }
}
