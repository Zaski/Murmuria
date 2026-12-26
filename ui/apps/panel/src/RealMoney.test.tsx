import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { api, type Usage } from "./api";
import { fmt, keysIn, t, txIn, usd } from "./i18n";
import { MONEY_CAP, RealMoney } from "./RealMoney";

function show(cap: number, paid = 0) {
  const now: Usage = { money: { month_cap_usd: cap, month_paid_usd: paid }, providers: [], working: 0, leads: 0 };
  vi.spyOn(api, "usageNow").mockResolvedValue(now);
  const put = vi.spyOn(api, "putSetting").mockResolvedValue(undefined);
  render(
    <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
      <RealMoney />
    </QueryClientProvider>,
  );
  return put;
}

const click = (name: string) => fireEvent.click(screen.getByRole("button", { name }));
const type = (value: string) => {
  fireEvent.change(screen.getByLabelText(t("money.limit")), { target: { value } });
  click(t("money.next"));
};

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("real money in Settings", () => {
  it("is off until the owner allows it, and asks twice before it can charge", async () => {
    const put = show(0);
    expect(await screen.findByText(t("money.off"))).toBeTruthy();
    expect(screen.getByText(usd(0))).toBeTruthy();
    click(t("money.allow"));
    type("20");
    expect(screen.getByRole("alertdialog")).toBeTruthy();
    expect(put).not.toHaveBeenCalled();
    click(fmt("money.confirm.yes", { cap: usd(20) }));
    await waitFor(() => expect(put).toHaveBeenCalledWith(MONEY_CAP, 20));
  });

  it("allows nothing when the owner cancels", async () => {
    const put = show(0);
    await screen.findByText(t("money.off"));
    click(t("money.allow"));
    type("20");
    click(t("money.cancel"));
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(put).not.toHaveBeenCalled();
  });

  it("asks again to raise the limit, and never to lower it or to switch it off", async () => {
    const put = show(20, 5);
    expect(await screen.findByText(fmt("money.ofCap", { cap: usd(20) }))).toBeTruthy();
    click(t("money.change"));
    type("50");
    expect(screen.getByRole("alertdialog")).toBeTruthy();
    click(t("money.cancel"));
    click(t("money.change"));
    type("10");
    await waitFor(() => expect(put).toHaveBeenCalledWith(MONEY_CAP, 10));
    await waitFor(() => expect(screen.getByRole("button", { name: t("money.stop") })).toBeTruthy());
    click(t("money.stop"));
    await waitFor(() => expect(put).toHaveBeenCalledWith(MONEY_CAP, 0));
  });

  it("words all of it in both languages", () => {
    const keys = keysIn("en", "money.");
    expect(keys.length).toBeGreaterThan(15);
    for (const k of keys) for (const l of ["es", "en"] as const) expect(txIn(l, k)).not.toBe(k);
  });
});
