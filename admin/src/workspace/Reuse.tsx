import { useState } from "react";
import { Link } from "react-router-dom";
import { api } from "@/api";
import { useAuth } from "@/auth";
import { Button, ErrorBanner, Input, Textarea } from "@/components/ui";
import type { MemoryReceipt } from "@/api-types/MemoryReceipt";
import type { SkillDetail } from "@/api-types/SkillDetail";
import type { Message } from "@/types";
import { userText } from "./messageText";
import { useAction } from "./useAction";

const labels = {
  title: "技能名称",
  inputs: "输入",
  outputs: "产出",
  options: "可调整项",
  steps: "步骤",
  checks: "检查规则",
  permissions: "所需权限",
  example: "示例",
};
type Recipe = Record<keyof typeof labels, string>;
export type ReuseContext = { bot: string; botName: string; source?: Message; insert: (text: string) => void };

function method(message: Message, user?: Message): Recipe {
  const ask = user ? userText(user.content, user.attachments) : "";
  const files = [...(user?.attachments?.map((a) => a.name) ?? []), ...(message.outputs?.map((a) => a.path) ?? [])];
  const table = /表格|统计|合计|csv|excel|数据分析/i.test(ask) || files.some((n) => /\.(xlsx?|csv)$/i.test(n));
  const code = /代码|测试|修复|调试|编程/.test(ask) || files.some((n) => /\.(rs|ts|py|js|go|tsx)$/i.test(n));
  const review = /检查|审核|复核|审查|核对/.test(ask);
  const compare = /对比|比较|差异/.test(ask);
  const translate = /翻译|译文/.test(ask);
  const count = ask.match(/([一二三四五六七八九十]|\d{1,2})\s*[条点项]/)?.[1];
  const shape = count
    ? `分 ${count} 点`
    : /表格/.test(ask) || /\n\s*\|[-:| ]+\|/.test(message.content)
    ? "用表格"
    : /markdown/i.test(ask)
    ? "用 Markdown"
    : "分条";
  const title = code
    ? review
      ? "代码复核"
      : "代码修改与验证"
    : table
    ? "整理并核对数据"
    : translate
    ? "翻译并校对"
    : compare
    ? "逐项比较资料"
    : review
    ? "复核资料"
    : "提炼要点";
  const steps = code
    ? "定位涉及的文件，确定变更范围，分项核实实现与验证证据。"
    : table
    ? "确认列名、单位和范围，处理空值与重复行，再按约定维度汇总。"
    : translate
    ? "识别专有名词，按段落翻译，保留标题、格式与引用。"
    : compare
    ? "确定共同维度，逐项摘取依据，并排比较，列出差异与适用条件。"
    : review
    ? "提取要求，逐项核实依据，按影响整理发现和修改建议。"
    : "通读资料，归纳主题，合并重复观点，按重要程度排序。";
  return {
    title,
    inputs: code ? "本次指定的代码和需求" : table ? "本次提供的数据表和统计口径" : "本次选择的资料和目标",
    outputs:
      shape + "给出" + (translate ? "译文" : table ? "汇总结果和关键差异" : review ? "发现、依据与建议" : "结果和关键依据"),
    options: [
      /先.*结论/.test(ask) ? "结论在前" : "",
      /中文/.test(ask) ? "中文" : "",
      /简短|简明|精简/.test(ask) ? "精简表达" : "",
      table ? "时间范围、分组维度" : "篇幅、受众",
    ]
      .filter(Boolean)
      .join("，"),
    steps,
    checks: [
      code
        ? "逐项对应改动与测试结果"
        : table
        ? "核对行数与合计，说明异常值"
        : translate
        ? "逐段核对术语、数字与专名"
        : "核对原文中的名称、数字和结论",
      /来源|引用|出处/.test(ask) ? "列出每条依据的出处" : "",
      count ? `核对条目总数为 ${count}` : "",
      "列出待确认项",
    ]
      .filter(Boolean)
      .join("，"),
    permissions: code && !review ? "读取指定代码，修改和测试时按当前工作区授权执行" : "读取本次选定的资料，在对话中返回结果",
    example: `给定${table ? "一张示例表" : code ? "一个示例模块" : "一份示例资料"}，按上述方式完成「${title}」。`,
  };
}
export function RecipeEditor({ message, context, save }: { message: Message; context: ReuseContext; save: boolean }) {
  const { token } = useAuth();
  const [data, change] = useState(() => method(message, context.source));
  const [saved, setSaved] = useState<SkillDetail>();
  const { run, busy, error } = useAction();
  const insert = () =>
    context.insert(
      [
        data.title,
        ...(["inputs", "outputs", "options", "steps", "checks", "permissions"] as const).map(
          (k) => labels[k] + " · " + data[k]
        ),
      ].join("\n")
    );
  if (saved)
    return (
      <div className="up-row">
        <span role="status">已保存个人技能「{saved.description}」</span>
        <button type="button" className="up-link" onClick={insert}>
          用在新草稿
        </button>
        <Link className="up-link" to="/skills">
          管理技能
        </Link>
      </div>
    );
  return (
    <div className="up-stack ws-method">
      <strong>{save ? "保存为个人技能" : "再按这个方式做一次"}</strong>
      <small>
        {save ? "通用步骤与示例 · 使用时按当时的权限执行" : "下方是可编辑的方法。放入输入框后，用「添加」选择这次的资料。"}
      </small>
      {(Object.keys(labels) as (keyof Recipe)[])
        .filter((k) => save || (k !== "example" && k !== "title"))
        .map((k) => {
          const props = {
            value: data[k],
            disabled: busy,
            onChange: (e: { target: { value: string } }) => change({ ...data, [k]: e.target.value }),
          };
          return (
            <label className="up-field" key={k}>
              {labels[k]}
              {k === "title" ? <Input {...props} maxLength={80} /> : <Textarea {...props} rows={2} maxLength={2000} />}
            </label>
          );
        })}
      <div className="up-row">
        <Button
          type="button"
          loading={busy}
          onClick={() =>
            save ? run(async () => setSaved(await api.post<SkillDetail>("/v1/routines/skill", token!, data))) : insert()
          }
        >
          {save ? "保存个人技能" : "放入输入框"}
        </Button>
      </div>
      {error && <ErrorBanner message={error} />}
    </div>
  );
}
export function Preference({ context }: { context: ReuseContext }) {
  const { token } = useAuth();
  const [content, edit] = useState("");
  const [expires, setEnd] = useState("");
  const [saved, setSaved] = useState<MemoryReceipt>();
  const { run, error, busy } = useAction();
  if (saved)
    return (
      <div className="up-row">
        <span role="status">{saved.pending ? "请核对新旧偏好" : "已保存偏好"}</span>
        <Link className="up-link" to={"/memories?id=" + saved.id}>
          {saved.pending ? "核对并确认" : "纠正或清除"}
        </Link>
      </div>
    );
  return (
    <div className="up-stack">
      <strong>记住偏好</strong>
      <span>个人工作区 · {context.botName} 的对话</span>
      <label className="up-field">
        今后怎么做
        <Textarea
          placeholder="例如：回答时先给结论，再列依据"
          rows={2}
          value={content}
          onChange={(e) => edit(e.target.value)}
        />
      </label>
      <label className="up-field">
        有效期 · {expires ? "按设备时区" : "留空长期生效"}
        <Input type="datetime-local" value={expires} onChange={(e) => setEnd(e.target.value)} />
      </label>
      <div className="up-row">
        <Button
          type="button"
          loading={busy}
          disabled={!content.trim()}
          onClick={() =>
            run(async () => {
              setSaved(
                await api.post<MemoryReceipt>("/v1/memory-control", token!, {
                  action: "create",
                  bot_id: context.bot,
                  content,
                  expires_at: expires ? new Date(expires).toISOString() : null,
                })
              );
            })
          }
        >
          保存偏好
        </Button>
        <Link className="up-link" to="/memories">
          已保存的偏好
        </Link>
      </div>
      {error && <ErrorBanner message={error} />}
    </div>
  );
}
