import { localizedLabels } from "@/i18n";
import type { ReviewLink } from "@/api-types/ReviewLink";
import type { ReviewFile } from "@/api-types/ReviewFile";

export const verificationNames: Record<string, string> = localizedLabels({
  passed: "验证通过", failed: "验证失败", stale: "验证已过期", missing: "验证记录缺失", not_run: "未运行验证",
});

export const decisionNames: Record<string, string> = localizedLabels({
  pending: "待验收", accepted: "已确认", changes_requested: "已要求修改", withdrawn: "已撤回验收",
});

export function taskLink(link: ReviewLink, review = false) {
  return `/conversations/${encodeURIComponent(link.conversation_id)}?turn=${encodeURIComponent(link.turn_id)}${review ? "&review=1" : ""}`;
}

export const kindNames: Record<string, string> = localizedLabels({
  added: "新增", modified: "修改", deleted: "删除", unchanged: "原件未改", unavailable: "对比信息缺失", attachment: "交付附件",
});

export const reasonNames: Record<string, string> = localizedLabels({
  baseline: "缺少基准版本", base_missing: "基准快照已清理", end_missing: "缺少结束快照",
  oversize: "文件超过快照上限", special: "特殊文件", private: "受保护文件",
  preview_limit: "文件较大", attachment_missing: "附件已清理", excluded: "快照范围外",
});

export function firstFile(files: ReviewFile[]) {
  return files.find(f => f.can_preview && ["added", "modified"].includes(f.kind))
    ?? files.find(f => f.kind === "attachment" && f.can_download)
    ?? files.find(f => f.can_diff || f.can_download)
    ?? files.find(f => f.kind !== "unchanged") ?? files[0];
}

export function csvPreview(text: string) {
  const lines: string[][] = [];
  let count = 0;
  let row: string[] = [], value = "", quoted = false, closed = false;
  const source = text.replace(/^\uFEFF/, "");
  for (let i = 0; i <= source.length; i++) {
    const char = source[i] ?? "\n";
    if (quoted) {
      if (char !== '"') value += char;
      else if (source[i + 1] === '"') { value += '"'; i++; }
      else { quoted = false; closed = true; }
    } else if (char === "," || char === "\r" || char === "\n") {
      if (char !== "," && !row.length && !value && !closed) continue;
      row.push(value);
      value = "";
      closed = false;
      if (row.length > 40) return null;
      if (char === ",") continue;
      if (lines.length && lines[0].length !== row.length) return null;
      if (lines.length < 51) lines.push(row);
      count++;
      row = [];
    } else if (closed) return null;
    else if (char === '"' && !value) quoted = true;
    else if (char === '"') return null;
    else value += char;
  }
  if (quoted || !count || lines[0].length < 2) return null;
  return { header: lines[0], rows: lines.slice(1), count: count - 1 };
}
