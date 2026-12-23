import { describe, expect, it } from "vitest";
import type { Message } from "./api";
import { collapse, tone } from "./Chat";
import { waitingDecision } from "./notices";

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

  it("gives each message its look", () => {
    expect(tone(msg(1, "lead", "notice", "task_done|1|t|b"))).toBe("done");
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

describe("questions in the chat", () => {
  it("a starling's question asks and the owner's answer reads as done", () => {
    expect(tone(msg(1, "lead", "notice", "question|7|12|builder|Which palette"))).toBe("ask");
    expect(tone(msg(2, "lead", "notice", "answered|7|12|Ink|Which palette"))).toBe("done");
  });
});
