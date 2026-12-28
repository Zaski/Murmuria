import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { api, type Cap, type Usage } from "./api";
import { Caps } from "./CapEditor";
import { fmt, t, tx } from "./i18n";

const cap = (pct: number, over: Partial<Cap> = {}): Cap => ({ pct, fixed: pct, above_global: false, clamped: false, source: { kind: "product_default" }, ...over });
const RESETS = Date.now() + 3 * 3_600_000;

function show(project: number | undefined, weekly: Cap) {
  const caps = { weekly, five_hour: cap(100), events: [] };
  vi.spyOn(api, "caps").mockResolvedValue(caps);
  vi.spyOn(api, "globalCaps").mockResolvedValue(caps);
  const window = { used_pct: 62, resets_at: RESETS };
  vi.spyOn(api, "usageNow").mockResolvedValue({ providers: [{ provider: "claude", windows: { weekly: window, five_hour: window } }] } as unknown as Usage);
  const add = vi.spyOn(api, "addCap").mockResolvedValue({ id: 1 });
  render(
    <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
      <Caps project={project} />
    </QueryClientProvider>,
  );
  return add;
}
const week = async () => within(await screen.findByRole("region", { name: tx("usage.window.weekly") }));
const slide = (card: Awaited<ReturnType<typeof week>>, to: number) => fireEvent.change(card.getByRole("slider"), { target: { value: String(to) } });

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("the usage caps", () => {
  it("says how much is used and what a temporary cap goes back to", async () => {
    show(1, cap(100, { fixed: 80, source: { kind: "temporary", rule: 3, ends_at: RESETS, ends_on_event: null } }));
    const card = await week();
    await waitFor(() => expect(card.getByText(fmt("caps.usedNow", { pct: 62 }))).toBeTruthy());
    expect(card.getByText(/80 %/)).toBeTruthy();
  });

  it("says when it goes over the cap for every project, and when that one holds it", async () => {
    show(1, cap(100, { above_global: true }));
    expect((await week()).getByText(new RegExp(t("caps.above")))).toBeTruthy();
    cleanup();
    show(1, cap(70, { clamped: true }));
    expect((await week()).getByText(new RegExp(t("caps.clamped")))).toBeTruthy();
  });

  it("saves nothing until it is asked to, and then a project's cap that lasts", async () => {
    const add = show(1, cap(80));
    const card = await week();
    slide(card, 70);
    expect(add).not.toHaveBeenCalled();
    fireEvent.click(card.getByRole("button", { name: fmt("caps.save", { pct: 70 }) }));
    await waitFor(() => expect(add).toHaveBeenCalledWith({ project_id: 1, window: "weekly", pct: 70, may_exceed_global: true, ends_at: null }));
  });

  it("can last only until the window starts again", async () => {
    const add = show(undefined, cap(70));
    const card = await week();
    slide(card, 100);
    fireEvent.click(await card.findByRole("checkbox"));
    fireEvent.click(card.getByRole("button", { name: fmt("caps.save", { pct: 100 }) }));
    await waitFor(() => expect(add).toHaveBeenCalledWith({ project_id: null, window: "weekly", pct: 100, may_exceed_global: false, ends_at: RESETS }));
  });

  it("leaves it as it was when the owner thinks better of it", async () => {
    const add = show(1, cap(80));
    const card = await week();
    slide(card, 30);
    fireEvent.click(card.getByRole("button", { name: t("money.cancel") }));
    expect((card.getByRole("slider") as HTMLInputElement).value).toBe("80");
    expect(add).not.toHaveBeenCalled();
  });
});
