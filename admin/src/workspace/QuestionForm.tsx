import { getLocale, tr } from "@/i18n";
import { useId, useRef, useState } from "react";
import { Check, ChevronLeft, PencilLine } from "lucide-react";
import { formatDate } from "@/api";
import { Button, ErrorBanner } from "@/components/ui";
import type { Approval } from "@/types";
import { clarification } from "./approvalText";
import "./question.css";

type Answer = { selected: string[]; custom: boolean; text: string };

function dueTime(value: string) {
  const date = new Date(value);
  return date.toDateString() === new Date().toDateString()
    ? date.toLocaleTimeString(getLocale(), { hour: "2-digit", minute: "2-digit" })
    : formatDate(value);
}

export function QuestionForm({ item, busy, disabled, error, onAnswer, onSkip }: {
  item: Approval; busy: boolean; disabled?: boolean; error: string | null;
  onAnswer: (answer: string) => void; onSkip: () => void;
}) {
  const { questions, canSkip } = clarification(item.action);
  const [step, setStep] = useState(0);
  const [answers, setAnswers] = useState<Answer[]>(() => questions.map(({ options }) =>
    ({ selected: [], custom: !options.length, text: "" })));
  const heading = useId();
  const card = useRef<HTMLElement>(null);
  const { question, options, multiple } = questions[step];
  const { selected, custom, text } = answers[step];
  const last = step === questions.length - 1;
  const values = answers.map((answer, index) => {
    const note = answer.custom && answer.text.trim();
    if (!questions[index].multiple) return answer.custom ? answer.text.trim() : answer.selected[0] ?? "";
    return note ? [...answer.selected, note] : answer.selected;
  });

  function update(patch: Partial<Answer>) {
    setAnswers(current => current.map((entry, i) => i === step ? { ...entry, ...patch } : entry));
  }

  function select(option: string) {
    if (!multiple) update({ selected: [option] });
    else update({ selected: selected.includes(option) ? selected.filter(s => s !== option) : [...selected, option] });
  }

  function move(index: number) {
    setStep(index);
    requestAnimationFrame(() => {
      const section = card.current;
      if (!section) return;
      const focus = section.querySelector<HTMLElement>("input:checked") ?? section.querySelector<HTMLElement>("input, textarea");
      (matchMedia("(pointer: coarse)").matches ? section : focus ?? section).focus({ preventScroll: true });
      section.scrollIntoView({ block: "nearest" });
    });
  }

  function advance() {
    if (!last) return move(step + 1);
    const first = values[0];
    onAnswer(values.length > 1 ? JSON.stringify({ answers: values }) : Array.isArray(first) ? first.join("；") : first);
  }

  return <section className="ws-pending-action ws-question" tabIndex={-1} ref={card}
    data-approval-id={item.id} aria-label={tr("需要你回答")}>
    <fieldset disabled={disabled || busy} aria-labelledby={heading}>
      <header>
        {questions.length > 1 && <div className="ws-question-progress">
          {step > 0 && <Button type="button" variant="ghost" icon={ChevronLeft} aria-label={tr("上一题")}
            title={tr("上一题")} onClick={() => move(step - 1)} />}
          <span>{step + 1} / {questions.length}</span>
        </div>}
        <h2 id={heading} aria-live="polite">{question}{multiple && <small>{tr("可多选")}</small>}</h2>
        <time dateTime={item.expires_at} title={formatDate(item.expires_at)}>{tr("{0} 到期", dueTime(item.expires_at))}</time>
      </header>
      {(!custom || multiple) && !!options.length && <div className="ws-answer-options" key={step}>
        {options.map((option, i) => <label key={i}>
          <input type={multiple ? "checkbox" : "radio"} name={heading} value={option}
            checked={selected.includes(option)} onChange={() => select(option)} />
          {!multiple && <span aria-hidden="true">{i + 1}.</span>}
          <span>{option}</span>
          {!multiple && selected.includes(option) && <Check aria-hidden="true" size={16} strokeWidth={2} />}
        </label>)}
      </div>}
      {custom && <textarea key={"answer-" + step} aria-label={question} value={text}
        autoFocus={!!options.length} rows={2} onChange={event => update({ text: event.target.value })}
        placeholder={multiple && options.length ? tr("填写补充内容") : tr("填写回答")} />}
      {error && <ErrorBanner message={error} />}
      <footer>
        {!!options.length && <Button type="button" size="sm" variant="ghost" className="ws-answer-toggle"
          icon={custom ? ChevronLeft : PencilLine} onClick={() => update({ custom: !custom })}>
          {custom ? multiple ? tr("取消补充") : tr("返回选项") : multiple ? tr("补充回答") : tr("自行填写")}
        </Button>}
        {canSkip && <Button type="button" size="sm" variant="ghost" onClick={onSkip}>
          {questions.length > 1 ? tr("跳过全部") : tr("跳过")}
        </Button>}
        <Button type="button" size="sm" variant="primary" loading={busy} onClick={advance}
          disabled={last ? !values.every(value => value.length) : !values[step].length}>
          {last ? tr("提交回答") : tr("下一题")}
        </Button>
      </footer>
    </fieldset>
  </section>;
}
