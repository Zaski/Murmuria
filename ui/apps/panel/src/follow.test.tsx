import { act, renderHook } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { useFollow } from "./Chat";

/** A box whose heights the test sets, since jsdom lays nothing out. */
function feed(height: number) {
  const el = document.createElement("div");
  const size = { all: height, seen: 300 };
  Object.defineProperty(el, "scrollHeight", { get: () => size.all });
  Object.defineProperty(el, "clientHeight", { get: () => size.seen });
  const scroll = (top: number) =>
    act(() => {
      el.scrollTop = top;
      el.dispatchEvent(new Event("scroll"));
    });
  return { box: { current: el }, size, scroll };
}

describe("a feed that follows its end", () => {
  it("keeps following when what is below grows without the reader moving", () => {
    const { box, size, scroll } = feed(1000);
    const { result, rerender } = renderHook(({ n }) => useFollow(box, n, false), { initialProps: { n: 1 } });
    scroll(700);
    size.all = 1500;
    scroll(700);
    rerender({ n: 2 });
    expect(box.current.scrollTop).toBe(1500);
    expect(result.current.unseen).toBe(0);
  });

  it("stays where the reader went up to and counts what arrives", () => {
    const { box, size, scroll } = feed(1000);
    const { result, rerender } = renderHook(({ n }) => useFollow(box, n, false), { initialProps: { n: 1 } });
    scroll(700);
    scroll(200);
    size.all = 1200;
    rerender({ n: 3 });
    expect(box.current.scrollTop).toBe(200);
    expect(result.current.unseen).toBe(2);
    scroll(900);
    expect(result.current.unseen).toBe(0);
  });
});
