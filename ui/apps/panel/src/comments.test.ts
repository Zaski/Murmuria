import { describe, expect, it } from "vitest";
import type { BacklogComment } from "./api";
import { commentText, oldestFirst } from "./comments";

const c = (id: number, created_at: number): BacklogComment => ({
  id,
  backlog_id: 1,
  body: `c${id}`,
  author: "user",
  created_at,
});

describe("backlog comments", () => {
  it("show the oldest first, keeping the order of those made together", () => {
    const list = [c(3, 30), c(1, 10), c(4, 20), c(2, 20)];
    expect(oldestFirst(list).map((x) => x.id)).toEqual([1, 2, 4, 3]);
    expect(list.map((x) => x.id)).toEqual([3, 1, 4, 2]);
  });

  it("are sent trimmed and never empty", () => {
    expect(commentText("  hola \n")).toBe("hola");
    expect(commentText(" \n\t ")).toBeNull();
    expect(commentText("")).toBeNull();
  });
});
