import { useRef, useState } from "react";
import { api, errorMessage } from "@/api";
import type { Prediction } from "@/api-types/Prediction";
import type { Replay } from "@/api-types/Replay";
import type { ReplayFrame } from "@/api-types/ReplayFrame";
import { useAuth } from "@/auth";
import { Button, ErrorBanner, Select, Textarea } from "@/components/ui";
import { useAsync } from "@/hooks";
import { tr } from "@/i18n";

function Compare({ frame, models, base, token }: {
  frame: ReplayFrame; models: Replay["models"]; base: string; token: string;
}) {
  const [model, setModel] = useState(Math.max(0, models.findIndex(m => m.provider === frame.provider && m.model === frame.model)));
  const [instruction, setInstruction] = useState("");
  const [prediction, setPrediction] = useState<Prediction | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const lock = useRef(false);
  async function compare() {
    if (lock.current || !models[model]) return;
    lock.current = true;
    setBusy(true);
    setError("");
    setPrediction(null);
    try {
      setPrediction(await api.post<Prediction>(base + "/compare", token, { attempt: frame.attempt, choice: models[model], instruction }));
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
      lock.current = false;
    }
  }
  return <>
    <div><strong>{tr("输入片段")}</strong><pre>{frame.input}</pre></div>
    <div><strong>{tr("原模型决策")}</strong><pre>{[frame.output, ...frame.actions].filter(Boolean).join("\n") || tr("未收到输出")}</pre></div>
    {!!frame.receipts.length && <div><strong>{tr("工具回执")}</strong><pre>{frame.receipts.join("\n")}</pre></div>}
    {frame.comparable && !!models.length ? <>
      <label>{tr("对比模型")}
        <Select value={model} disabled={busy} onChange={e => { setModel(Number(e.target.value)); setPrediction(null); }}>
          {models.map((m, i) => <option key={i} value={i}>{m.provider} / {m.model}</option>)}
        </Select>
      </label>
      <label>{tr("附加要求（可选）")}
        <Textarea disabled={busy} value={instruction} maxLength={2000} rows={2}
          onChange={e => { setInstruction(e.target.value); setPrediction(null); }} />
      </label>
      <div className="ws-replay-action">
        <Button type="button" loading={busy} onClick={() => void compare()}>{tr("对比决策")}</Button>
        <span>{tr("将保存的输入发送给所选模型，按用量计费。工具操作仅预览。")}</span>
      </div>
    </> : <p>{tr("这一步仅可查看记录")}</p>}
    {error && <ErrorBanner message={error} />}
    {prediction && <div role="status">
      <strong>{tr("模拟决策")}</strong>{prediction.tokens !== null && " · " + prediction.tokens + " tokens"}
      <pre>{[prediction.output, ...prediction.actions].filter(Boolean).join("\n") || tr("未收到输出")}</pre>
    </div>}
  </>;
}

function ReplaySteps({ turn, token }: { turn: string; token: string }) {
  const base = "/v1/turns/" + encodeURIComponent(turn) + "/execution";
  const [index, setIndex] = useState(0);
  const info = useAsync(signal => api.get<Replay>(base + "/replay", token, undefined, signal), [base, token]);
  if (info.error) return <ErrorBanner message={info.error} onRetry={info.reload} />;
  if (!info.data) return <p role="status">{tr("正在读取执行详情…")}</p>;
  const { frames, models } = info.data;
  const frame = frames[index];
  if (!frame) return <p>{tr("本次没有保存模型决策")}</p>;
  return <section className="ws-replay">
    <label>{tr("回放步骤")}
      <Select value={index} onChange={e => setIndex(Number(e.target.value))}>
        {frames.map((f, i) => <option key={f.attempt} value={i}>{tr("第 {0} 步 · 请求 {1}", f.step, i + 1)} · {f.model}</option>)}
      </Select>
    </label>
    <Compare key={frame.attempt} frame={frame} models={models} base={base} token={token} />
  </section>;
}

export function ReplayPanel({ turn }: { turn: string }) {
  const { token } = useAuth();
  const [open, setOpen] = useState(false);
  return <details className="ws-exec-usage" onToggle={e => setOpen(e.currentTarget.open)}>
    <summary>{tr("回放与对比")}</summary>
    {open && token && <ReplaySteps turn={turn} token={token} />}
  </details>;
}
