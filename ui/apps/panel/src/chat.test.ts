import { describe, expect, it } from "vitest";
import type { Message } from "./api";
import { collapse, tone } from "./Chat";
import { noticeText, waitingDecision } from "./notices";

const msg = (id: number, author: "user" | "lead", kind: Message["kind"], body: string): Message => ({
  id,
  project_id: 1,
  author,
  kind,
  body,
  created_at: id,
});

describe("chat", () => {
  it("shows a repeated notice once, with how many times", () => {
    const list = [
      msg(1, "user", "text", "hi"),
      msg(2, "lead", "error", "lead_failed|x"),
      msg(3, "lead", "error", "lead_failed|x"),
      msg(4, "lead", "error", "lead_failed|y"),
      msg(5, "lead", "text", "ok"),
      msg(6, "lead", "text", "ok"),
    ];
    expect(collapse(list).map((x) => [x.m.id, x.times])).toEqual([
      [1, 1],
      [4, 3],
      [5, 1],
      [6, 1],
    ]);
  });

  it("puts the notices of one kind in a row behind the latest, and never a question", () => {
    const list = [
      msg(1, "lead", "notice", "limit|1|a"),
      msg(2, "lead", "notice", "task_cap|2|b"),
      msg(3, "lead", "notice", "limit|3|c"),
      msg(4, "lead", "notice", "question|7|12|starling|One"),
      msg(5, "lead", "notice", "question|7|13|starling|Two"),
      msg(6, "user", "text", "hi"),
      msg(7, "lead", "notice", "limit|4|d"),
    ];
    expect(collapse(list).map((x) => [x.m.id, x.before.map((b) => b.id)])).toEqual([[2, []], [3, [1]], [4, []], [5, []], [6, []], [7, []]]);
  });

  it("gives each message its look", () => {
    expect(tone(msg(1, "lead", "notice", "task_done|1|t|b"))).toBe("done");
    expect(tone(msg(1, "lead", "notice", "task_integrated|1|t|abc1234|1"))).toBe("done");
    expect(tone(msg(1, "lead", "notice", "integration_failed|1|checks|t"))).toBe("problem");
    expect(tone(msg(1, "lead", "notice", "decision|3"))).toBe("ask");
    expect(tone(msg(1, "lead", "notice", "task_waiting|1|t|4"))).toBe("ask");
    expect(tone(msg(1, "lead", "error", "lead_failed|x"))).toBe("problem");
    expect(tone(msg(1, "lead", "notice", "lead_limit|1|x"))).toBe("info");
    expect(tone(msg(1, "user", "text", "hola"))).toBe("talk");
  });

  it("finds the decision a task's question became", () => {
    expect(waitingDecision("task_waiting|1|Precios|4")).toBe(4);
    expect(waitingDecision("task_waiting|1|Precios")).toBeNull();
    expect(waitingDecision("task_waiting|1|Precios|x")).toBeNull();
  });
});

describe("a lead waiting for its model", () => {
  it("is an info notice in plain words, with no codes or ids, in both languages", async () => {
    const { txIn } = await import("./i18n");
    for (const state of ["downloading", "down", "busy", "unreachable", "something_new"]) {
      const body = `lead_model_wait|huihui_ai/qwen3.8-abliterated:27b|${state}`;
      expect(tone(msg(1, "lead", "notice", body))).toBe("info");
      const text = noticeText({ body });
      expect(text).not.toMatch(/\||lead_model_wait|qwen|[a-z]+_[a-z]+|\{|\}/);
      expect(text.length).toBeGreaterThan(20);
      const key = `notice.lead_model_wait.${state === "something_new" ? "other" : state}`;
      expect(txIn("es", key)).not.toBe(txIn("en", key));
      expect(txIn("es", key)).not.toBe(key);
    }
  });
});

describe("questions in the chat", () => {
  it("a starling's question asks and the owner's answer reads as done", () => {
    expect(tone(msg(1, "lead", "notice", "question|7|12|starling|Which palette"))).toBe("ask");
    expect(tone(msg(2, "lead", "notice", "answered|7|12|Ink|Which palette"))).toBe("done");
  });
});
