import { describe, expect, it } from "vitest";
import { address, draft, readEntry, requestFor, serverEntries } from "./mcpConfig";

const url = "https://example.org/mcp";

describe("MCP 配置导入", () => {
  it("保留服务顺序，允许跳过错误条目，只提交已选择的服务", () => {
    const entries = serverEntries(JSON.stringify({ mcpServers: {
      "空配置": {}, "进度": { url, disabled: true }, "命令": { command: "python3" },
    } }));
    expect(entries.map(([name]) => name)).toEqual(["空配置", "进度", "命令"]);
    expect(() => readEntry(entries[0])).toThrow(/url 或 command/);
    expect(requestFor(readEntry(entries[1]), false).body).toMatchObject({ name: "进度", url, enabled: false });
  });

  it("识别单个 HTTP 服务和 servers 映射，名称留空时使用主机名", () => {
    const direct = readEntry(serverEntries(JSON.stringify({ type: "http", url }))[0]);
    expect(direct.name).toBe("example.org");
    expect(requestFor({ ...draft(), url }, false).body).toMatchObject({ name: direct.name, auth_secret: "" });
    expect(readEntry(serverEntries(JSON.stringify({ servers: { docs: { url } } }))[0]).name).toBe("docs");
  });

  it("令牌只写入凭证库，重试提交时复用已写入的凭证", () => {
    const form = readEntry(["进度", { url, headers: { authorization: "Bearer fake-token" } }]);
    expect(form.auth).toBe("bearer");
    const { body, secrets } = requestFor(form, false);
    expect(secrets).toHaveLength(1);
    expect(secrets[0].value).toBe("Bearer fake-token");
    expect(JSON.stringify(body)).not.toContain("fake-token");
    expect(body).toMatchObject({ auth_header: "Authorization", auth_secret: secrets[0].name });
    const written = new Map([[secrets[0].value, secrets[0].name]]);
    expect(requestFor(form, false, written)).toEqual({ body, secrets: [] });
  });

  it("自定义认证头保留原始名称和值", () => {
    const form = readEntry(["进度", { url, headers: { "X-Token": "Bearer example" } }]);
    expect(form.auth).toBe("header");
    const { body, secrets } = requestFor(form, false);
    expect(body).toMatchObject({ auth_header: "X-Token" });
    expect(secrets[0].value).toBe("Bearer example");
  });

  it("引用本地变量和外部凭证时要求重新绑定", () => {
    const form = readEntry(["进度", { url, headers: { Authorization: "Bearer ${API_KEY}" } }]);
    expect(() => requestFor(form, false)).toThrow(/凭证/);
    form.credential.saved = "existing";
    expect(requestFor(form, false)).toMatchObject({ body: { auth_secret: "existing" }, secrets: [] });
    const command = readEntry(["文档", { command: "python3", env: { API_KEY: "secret:unknown" } }]);
    expect(() => requestFor(command, true)).toThrow(/API_KEY/);
  });

  it("管理员可导入带空格的参数与加密环境变量，普通用户不能启动命令", () => {
    const args = ["-y", "server", "/folder with spaces"];
    const form = readEntry(["文档", { command: "npx", args, cwd: "docs", env: { API_KEY: "demo" } }]);
    expect(() => requestFor(form, false)).toThrow(/管理员/);
    const { body, secrets } = requestFor(form, true);
    expect(body).toMatchObject({ command: "npx", cwd: "docs", args, env: { API_KEY: "secret:" + secrets[0].name } });
    expect(JSON.stringify(body)).not.toContain("demo");
    expect(requestFor({ ...form, env: {} }, true).body).toMatchObject({ env: undefined });
  });

  it("切换认证方式时清除上一次的凭证引用", () => {
    const oauth = { ...draft(), url, auth: "oauth" as const, tokenUrl: url + "/token", clientId: "app" };
    expect(() => requestFor(oauth, false)).toThrow(/客户端密钥/);
    oauth.refreshToken = "saved_token";
    expect(requestFor(oauth, false).body).toMatchObject({ auth_secret: "", oauth_refresh_token: "saved_token" });
    expect(requestFor({ ...oauth, auth: "none" }, false).body).toMatchObject({ auth_secret: "", oauth_refresh_token: "" });
  });

  it("拒绝不可识别的配置，避免静默忽略认证项", () => {
    expect(() => serverEntries("{")).toThrow(/JSON 格式/);
    expect(() => serverEntries("{}")).toThrow(/mcpServers/);
    expect(() => readEntry(["", { url, command: "npx" }])).toThrow(/其中一项/);
    expect(() => readEntry(["", { url, headers: { a: "1", b: "2" } }])).toThrow(/一个认证请求头/);
    expect(() => readEntry(["", { command: "python3", args: [1] }])).toThrow(/args/);
    expect(() => readEntry(["", { url, type: "sse" }])).toThrow(/HTTP/);
    expect(() => readEntry(["", { url, disabled: "false" }])).toThrow(/disabled/);
  });

  it.each(["file:///tmp/test", "https://user:pass@example.org", url + "?api_key=test", url + "/${TOKEN}"])(
    "阻止无效地址或包含凭证的地址 %s", value => expect(() => address(value)).toThrow(),
  );
});
