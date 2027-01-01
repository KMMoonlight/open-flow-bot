import { describe, expect, it } from "vitest";
import { parseSkillDocument, readSkillFile, skillErrors, skillRequest } from "./skillDocument";

const base = { name: "brief-2", description: "整理会议结论", content: "# 纪要", pinned: false };
const source = "---\nname: brief-2\ndescription: 整理会议结论\n---\n# 纪要";

describe("个人技能", () => {
  it("手填与加载的内容采用相同的字符上限，允许编辑已有的旧名称", () => {
    expect(skillErrors({ ...base, name: "a".repeat(64), description: "会".repeat(1024), content: "𠮷".repeat(100000) })).toEqual({});
    expect(Object.keys(skillErrors({ ...base, name: "a".repeat(65), description: "会".repeat(1025), content: "𠮷".repeat(100001) })))
      .toEqual(["name", "description", "content"]);
    for (const name of ["", "../bad", "-bad", "bad-", "Bad", "bad--name", "old_name"]) {
      expect(skillErrors({ ...base, name }).name).toBeTruthy();
    }
    expect(skillErrors({ ...base, name: "old_name" }, true)).toEqual({});
    expect(skillRequest(base, false)).toEqual({ ...base, create_only: true });
    expect(skillRequest(base, true).create_only).toBe(false);
  });

  it("按内容读取任意文件名，支持 BOM、CRLF、折叠描述、正文分隔线和固定状态", async () => {
    const raw = "\uFEFF---\nname: brief-2\ndescription: >\n  整理\n  会议结论\npinned: true\nmetadata:\n  version: '2'\n---\n# 纪要\n---\n正文";
    const file = new File([raw.replaceAll("\n", "\r\n")], "流程.txt");
    const form = await readSkillFile(file);
    expect(form).toMatchObject({ ...base, description: "整理 会议结论", content: "# 纪要\n---\n正文", pinned: true });
    const edited = { ...form, name: "new-name", description: "摘要: 周报 #1", pinned: false };
    const roundTrip = parseSkillDocument(skillRequest(edited, false).content);
    expect(roundTrip).toMatchObject({ name: edited.name, description: edited.description, pinned: false, header: { metadata: { version: "2" } } });
    expect(roundTrip.content).toBe(form.content);
  });

  it("拒绝无法解码的文本", async () => {
    await expect(readSkillFile(new File([new Uint8Array([255])], "SKILL.md"))).rejects.toThrow(/UTF-8/);
  });

  it.each([
    ["# 只有正文", /name/],
    [source.replace("\n---\n#", "\n#"), /---/],
    [source.replace("brief-2", "[bad"), /YAML/],
    [source.replace("brief-2", "brief\nname: other"), /YAML/],
    [source.replace("brief-2", "a--b"), /name/],
    [source.replace("整理会议结论", "   "), /description/],
    [source.replace("整理会议结论", "[a, b]"), /description/],
    [source.replace("整理会议结论", "描述\npinned: maybe"), /pinned/],
    [source.replace("整理会议结论", "描述\nmetadata: a"), /metadata/],
    [source.replace("整理会议结论", "描述\ncompatibility: " + "a".repeat(501)), /compatibility/],
    [source.replace("# 纪要", "  \n"), /正文/],
    [source + "\0", /正文/],
  ] as const)("提示对应格式错误 %#", (text, pattern) => {
    expect(() => parseSkillDocument(text)).toThrow(pattern);
  });
});
