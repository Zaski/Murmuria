import { describe, expect, it } from "vitest";
import { blocks } from "./prose";
import { points } from "./Decisions";

describe("documentation text", () => {
  it("reads headings, lists, quotes and paragraphs", () => {
    const b = blocks("# Report\n\nWhat was done:\n- one\n- two\n  still two\n\n1. first\n2. second\n> a quote\n\nLast line\nwraps");
    expect(b).toEqual([
      { kind: "h", level: 1, text: "Report" },
      { kind: "p", text: "What was done:" },
      { kind: "ul", items: ["one", "two still two"] },
      { kind: "ol", items: ["first", "second"] },
      { kind: "quote", text: "a quote" },
      { kind: "p", text: "Last line wraps" },
    ]);
  });

  it("keeps code blocks exactly, even unclosed", () => {
    expect(blocks("Patch:\n```diff\n- old\n+ new\n  # kept\n```\nAfter")).toEqual([
      { kind: "p", text: "Patch:" },
      { kind: "code", text: "- old\n+ new\n  # kept" },
      { kind: "p", text: "After" },
    ]);
    expect(blocks("```\nopen")).toEqual([{ kind: "code", text: "open" }]);
  });

  it("never lets markup through as markup", () => {
    expect(blocks("<script>x</script>")).toEqual([{ kind: "p", text: "<script>x</script>" }]);
  });
});

describe("pros and cons", () => {
  it("split on semicolons and new lines, without bullets", () => {
    expect(points("Fast; cheap\n- easy to undo")).toEqual(["Fast", "cheap", "easy to undo"]);
    expect(points("")).toEqual([]);
  });
});
