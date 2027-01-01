import { tr } from "@/i18n";
import { parse, stringify } from "yaml";

export interface SkillForm {
  name: string;
  description: string;
  content: string;
  pinned: boolean;
  header?: Record<string, unknown>;
}

export type SkillField = "name" | "description" | "content";

export function skillErrors(form: SkillForm, editing = false) {
  const errors: Partial<Record<SkillField, string>> = {};
  const name = form.name.trim();
  if (!name) errors.name = tr("请填写技能名称");
  else if (!editing && (name.length > 64 || !/^[a-z0-9]+(?:-[a-z0-9]+)*$/.test(name))) {
    errors.name = tr("名称请用 1 至 64 个小写字母或数字，单词之间可用一个短横线");
  }
  const description = form.description.trim();
  if (!description || description.includes("\0") || Array.from(description).length > 1024) {
    errors.description = tr("请填写 1 至 1024 字的描述");
  }
  if (!form.content.trim() || form.content.includes("\0") || Array.from(form.content).length > 100000) {
    errors.content = tr("请填写 1 至 100000 字的技能正文");
  }
  return errors;
}

export const startsSkillDocument = (text: string) => /^\uFEFF?---(?:\r?\n|$)/.test(text);

function scalar(value: unknown) {
  if (typeof value === "number") return String(value);
  return typeof value === "string" ? value.trim().replace(/\s*\n\s*/g, " ") : "";
}

export function parseSkillDocument(text: string): SkillForm {
  const raw = text.replace(/^\uFEFF/, "").replace(/\r\n/g, "\n");
  if (!raw.startsWith("---\n")) throw new Error(tr("请在文件开头用 --- 包围 name 和 description"));
  const rest = raw.slice(4);
  const end = /^---[ \t]*(?:\n|$)/m.exec(rest);
  if (!end) throw new Error(tr("请在 YAML 头部末尾单独写一行 ---"));
  const head = rest.slice(0, end.index);
  if (new TextEncoder().encode(head).length > 16384) throw new Error(tr("请将技能的 YAML 头部缩短至 16 KB 以内"));
  let header: Record<string, unknown>;
  try {
    header = parse(head, { maxAliasCount: 50, stringKeys: true });
  } catch {
    throw new Error(tr("请检查 SKILL.md 开头的 YAML 格式和重复字段"));
  }
  if (!header || typeof header !== "object" || Array.isArray(header)) {
    throw new Error(tr("请在 YAML 头部填写 name 和 description"));
  }
  const { name, description, pinned, metadata, compatibility } = header;
  if (pinned !== undefined && typeof pinned !== "boolean") throw new Error(tr("请将 pinned 设为 true 或 false"));
  if (metadata !== undefined && (!metadata || typeof metadata !== "object" || Array.isArray(metadata))) {
    throw new Error(tr("请用键值对填写 metadata"));
  }
  if (compatibility !== undefined && (typeof compatibility !== "string" || !compatibility.trim() || Array.from(compatibility.trim()).length > 500)) {
    throw new Error(tr("请在 compatibility 中填写 1 至 500 字的环境要求"));
  }
  const form = {
    name: scalar(name),
    description: scalar(description),
    content: rest.slice(end.index + end[0].length).trim(),
    pinned: pinned ?? false,
    header,
  };
  const errors = skillErrors(form);
  if (errors.name) throw new Error(tr("name 字段有误。") + errors.name);
  if (errors.description) throw new Error(tr("description 字段有误。") + errors.description);
  if (errors.content) throw new Error(errors.content);
  return form;
}

export async function readSkillFile(file: File) {
  if (file.size > 4 * 100000 + 16384 + 16) throw new Error(tr("请选择 YAML 头部在 16 KB 以内、正文在 10 万字以内的技能文件"));
  let text: string;
  try {
    text = new TextDecoder("utf-8", { fatal: true }).decode(await file.arrayBuffer());
  } catch {
    throw new Error(tr("读取失败，请重新选择 UTF-8 文本文件"));
  }
  return parseSkillDocument(text);
}

export function skillRequest(form: SkillForm, editing: boolean) {
  const name = form.name.trim();
  const description = form.description.trim();
  const pinned = form.pinned;
  const content = form.header
    ? "---\n" + stringify({ ...form.header, name, description, pinned }, { lineWidth: 0 }) + "---\n" + form.content
    : form.content;
  return { name, description, content, pinned, create_only: !editing };
}
