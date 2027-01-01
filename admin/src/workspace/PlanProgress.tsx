import { tr } from "@/i18n";
import type { Turn } from "@/types";
import { turnFinished } from "./useChatFeed";

export function PlanProgress({ turn }: { turn: Turn }) {
  const plan = turn.plan;
  if (!plan || plan.phase === "cancelled") return null;
  const active = !turnFinished(turn);
  if (plan.phase === "draft") {
    const message = active ? tr("只读规划中") :
      turn.status === "completed" && plan.steps.length
        ? tr("只读规划 · 直接发送修改意见，回复「执行」开始，或回复「取消计划」退出")
        : tr("只读规划 · 请补充要求，让助手列出编号步骤，或回复「取消计划」");
    return <div className="ws-plan" role="status">{message}</div>;
  }
  const { completed, steps } = plan;
  const current = active && turn.status === "running" ? steps[completed] : undefined;
  const incomplete = !active && completed < steps.length;
  const blocked = plan.checks?.[completed]?.status === "blocked";
  return <details className="ws-plan">
    <summary>
      <span role="status">{blocked ? tr("第 {0} 步受阻 · 已完成 {1}/{2}", completed + 1, completed, steps.length) : incomplete ? tr("本轮已结束 · 已回报完成 {0}/{1}", completed, steps.length) : tr("计划进度 · 已完成 {0}/{1}", completed, steps.length)}{current && " · " + current}</span>
    </summary>
    <ol aria-label={tr("计划步骤")}>
      {steps.map((step, index) => {
        const check = plan.checks?.[index];
        const label = check?.status === "verified" ? tr("已验证") : check?.status === "reported" ? tr("助手已回报") :
          check?.status === "blocked" ? tr("受阻") : index < completed ? tr("已完成") :
          index === completed && current ? tr("进行中") : incomplete ? tr("待核对") : tr("待完成");
        return <li key={index} aria-current={index === completed && current ? "step" : undefined}>
          <span>{label}</span>{step}
          {check?.status !== "blocked" && check?.result && <div>{check.result}</div>}
          {check?.evidence.map((item, i) => <div key={i}>{item}</div>)}
        </li>;
      })}
    </ol>
  </details>;
}
