import { describe, expect, it } from "vitest";
import type { ReviewFile } from "@/api-types/ReviewFile";
import { csvPreview, firstFile, taskLink } from "./reviewText";

const input: ReviewFile = {
  key: "i", kind: "unchanged", path: "original.csv", reason: null, size: 1, old_size: 1,
  can_diff: false, can_preview: true, can_download: true, can_select: true,
};

describe("delivery review", () => {
  it("counts CSV records, escaping quotes, CRLF, embedded line breaks and a missing final newline", () => {
    const csv = '\uFEFFid,name\r\n"1","J, J"\r\n"2","A\n""B"""\r\n\r\n3,';
    expect(csvPreview(csv)).toEqual({ header: ["id", "name"], count: 3,
      rows: [["1", "J, J"], ["2", 'A\n"B"'], ["3", ""]] });
    expect(csvPreview("a,b\n")?.count).toBe(0);
  });

  it("renders a bounded table without changing the total record count", () => {
    const data = csvPreview("id,name\n" + "1,a\n".repeat(125));
    expect(data?.count).toBe(125);
    expect(data?.rows).toHaveLength(50);
  });

  it("falls back to text for ambiguous or very wide data", () => {
    for (const text of ["", "only", "a,b\n1", 'a,b\n1,"a', 'a,b\n1,"a"z', 'a,b\na",b', "a,".repeat(41)])
      expect(csvPreview(text)).toBeNull();
  });

  it("prefers a result to an input, including after the snapshot expires", () => {
    const output = { ...input, kind: "added", key: "o" };
    const attachment = { ...input, kind: "attachment", key: "a" };
    expect(firstFile([input, output, attachment])).toBe(output);
    expect(firstFile([input, attachment])).toBe(attachment);
    expect(firstFile([input, output].map(f => ({ ...f, can_preview: false, can_download: false })))?.key).toBe("o");
    expect(firstFile([])).toBeUndefined();
  });

  it("links back to the exact turn even after the conversation has advanced", () => {
    const link = { conversation_id: "id/a", turn_id: "id?b" };
    expect(taskLink(link, true)).toBe("/conversations/id%2Fa?turn=id%3Fb&review=1");
    expect(taskLink(link)).toBe("/conversations/id%2Fa?turn=id%3Fb");
  });
});
