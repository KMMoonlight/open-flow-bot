import { describe, expect, it } from "vitest";
import type { ConversationSummary } from "@/types";
import { commandOptions, matchingChats, slashCommand, type CommandActions } from "./slashCommands";

describe("slash commands", () => {
  it("accepts complete leading tokens, including multiline arguments and the side alias", () => {
    for (const name of ["new", "resume", "plan", "btw"])
      expect(slashCommand("  /" + name + "  ")).toEqual({ name, argument: "" });
    for (const name of ["side", "btw"])
      expect(slashCommand("/" + name + "\n  第一行\n第二行  ")).toEqual({ name: "btw", argument: "第一行\n第二行" });
    expect(slashCommand("/new /tmp/report")).toEqual({ name: "new", argument: "/tmp/report" });
  });

  it("keeps discussion, paths and ordinary skills on their original routes", () => {
    for (const input of ["这是 /new", "> /btw 例子", "/planner", "/plan.md", "/sidebar", "/new/file", "/resume.md", "/stopwatch", "/review", "/minutes", "继续"])
      expect(slashCommand(input)).toBeNull();
  });

  it("lists available commands and finds aliases without crowding out skills", () => {
    const home: CommandActions = { start() {} };
    const names = (actions: CommandActions, query = "") => commandOptions(actions, query).map(item => item.name);
    expect(names(home)).toEqual(["new", "resume", "plan"]);
    const running = { ...home, ask() {}, resume() {} };
    expect(names(running)).toEqual(["new", "resume", "plan", "btw"]);
    expect(names(running, "s")).toEqual(["side"]);
  });

  it.each(["team", "model", "stop", "pause", "history"])("treats /%s as ordinary text", name => {
    expect(slashCommand("/" + name)).toBeNull();
    expect(slashCommand("/" + name + " 示例")).toBeNull();
    expect(commandOptions({ start() {}, ask() {}, resume() {} }, name)).toEqual([]);
  });

  it("prioritizes exact titles and searches by ID prefix, keeping the current chat out", () => {
    const recent = [
      { id: "abc123", title: "月报总结" }, { id: "abc456", title: "月报" }, { id: "abc789", title: "月报" },
    ] as ConversationSummary[];
    expect(matchingChats(recent, "abc456", "月报")).toEqual([recent[2]]);
    expect(matchingChats(recent, undefined, "ABC1")).toEqual([recent[0]]);
    expect(matchingChats(recent, "abc456", "报")).toEqual([recent[0], recent[2]]);
    expect(matchingChats(recent, undefined, "日报")).toEqual([]);
  });
});
