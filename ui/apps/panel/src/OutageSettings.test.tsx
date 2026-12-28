import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api, type ProviderHealth, type Setting, type Usage } from "./api";
import { useLive } from "./events";
import { fmt, keysIn, t, tx, usd } from "./i18n";
import { SettingsPanel } from "./Settings";

vi.mock("@tanstack/react-router", () => ({
  Link: ({ children }: { children?: ReactNode }) => <a href="/">{children}</a>,
}));

const set = (key: string, value: unknown, source: Setting["source"] = "global"): Setting => ({ key, value, source, inherited: [] });

const DEFAULTS = {
  "usage.when_out": ["provider", "local", "wait"],
  "usage.when_out_roles": ["starling"],
  "usage.local_model": "auto",
  "usage.other_models": [] as string[],
  "usage.extra_cap_usd": 0,
};

type Overrides = Partial<Record<keyof typeof DEFAULTS, unknown>>;
type Sources = Partial<Record<keyof typeof DEFAULTS, Setting["source"]>>;

const model = (provider: string, id: string, label: string, location: "local" | "remote" = "remote", state = "ready") => ({
  provider,
  id,
  ref: `${provider}:${id}`,
  label,
  location,
  state,
});

const OLLAMA = {
  id: "ollama",
  name: "Ollama",
  kind: "ollama",
  location: "local",
  state: "ready",
  models: [model("ollama", "qwen3:27b", "qwen3 27b", "local")],
};
const CLAUDE = { id: "claude", name: "Claude", kind: "claude_cli", location: "remote", state: "ready", models: [model("claude", "sonnet", "Sonnet")] };
const OPENAI = {
  id: "openai",
  name: "OpenAI",
  kind: "openai_compatible",
  location: "remote",
  state: "ready",
  models: [model("openai", "gpt-mini", "gpt mini"), model("openai", "gpt-big", "gpt big")],
};
const asProviders = (...p: object[]) => p as unknown as ProviderHealth[];

function show(over: Overrides = {}, project?: number, sources: Sources = {}, providers = asProviders(CLAUDE, OLLAMA, OPENAI), monthCap = 300) {
  const rows = () =>
    (Object.keys(DEFAULTS) as (keyof typeof DEFAULTS)[]).map((k) => set(k, k in over ? over[k] : DEFAULTS[k], sources[k]));
  const settings = vi.spyOn(api, "settings").mockImplementation(async () => rows());
  vi.spyOn(api, "providers").mockResolvedValue(providers);
  vi.spyOn(api, "departments").mockResolvedValue({ exposed: false, request: 0, departments: [] });
  vi.spyOn(api, "usageNow").mockResolvedValue({ money: { month_cap_usd: monthCap, month_paid_usd: 0 } } as unknown as Usage);
  const put = vi.spyOn(api, "putSetting").mockResolvedValue(undefined);
  const client = new QueryClient({ defaultOptions: { queries: { staleTime: Infinity, retry: false } } });
  const view = render(
    <QueryClientProvider client={client}>
      <SettingsPanel project={project} />
    </QueryClientProvider>,
  );
  return { put, settings, client, view };
}

const saved = (put: { mock: { calls: unknown[][] } }, ...args: unknown[]) =>
  waitFor(() => expect(put.mock.calls.at(-1)).toEqual(args));

const way = (w: string) => screen.getByRole("switch", { name: tx(`out.way.${w}`) });
const names = () => screen.getAllByRole("switch").map((b) => b.textContent?.replace(tx("out.way.on"), "").replace(tx("out.way.off"), ""));
const order = () => names();
const section = () => within(screen.getByRole("heading", { name: t("out.title") }).closest("section")!);

beforeEach(() => useLive.setState({ connected: false }));
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("the ways when usage runs out", () => {
  it("lists the four ways in the saved order, the ones left out after it", async () => {
    show();
    await screen.findByRole("heading", { name: t("out.title") });
    expect(order()).toEqual(["provider", "local", "wait", "extra"].map((w) => tx(`out.way.${w}`)));
    expect(way("provider").getAttribute("aria-checked")).toBe("true");
    expect(way("wait").getAttribute("aria-checked")).toBe("true");
    expect(way("extra").getAttribute("aria-checked")).toBe("false");
  });

  it("switches a way off and on without moving any row", async () => {
    const { put } = show();
    await screen.findByRole("heading", { name: t("out.title") });
    const before = order();
    fireEvent.click(way("local"));
    await saved(put, "usage.when_out", ["provider", "wait"], undefined);
    expect(order()).toEqual(before);
    expect(way("local").getAttribute("aria-checked")).toBe("false");
    fireEvent.click(way("extra"));
    await saved(put, "usage.when_out", ["provider", "wait", "extra"], undefined);
    fireEvent.click(way("local"));
    await saved(put, "usage.when_out", ["provider", "local", "wait", "extra"], undefined);
    expect(order()).toEqual(before);
  });

  it("never lets the last way on be switched off", async () => {
    const { put } = show({ "usage.when_out": ["wait"] });
    await screen.findByRole("heading", { name: t("out.title") });
    const last = way("wait");
    expect(last.getAttribute("aria-disabled")).toBe("true");
    expect(last.getAttribute("aria-checked")).toBe("true");
    fireEvent.click(last);
    expect(put).not.toHaveBeenCalled();
    expect(last.getAttribute("aria-checked")).toBe("true");
    expect(way("provider").getAttribute("aria-disabled")).toBeNull();
  });

  it("moves a way up or down and saves only the ways that are on, in that order", async () => {
    const { put } = show();
    await screen.findByRole("heading", { name: t("out.title") });
    fireEvent.click(screen.getByRole("button", { name: fmt("out.way.up", { way: tx("out.way.wait") }) }));
    await saved(put, "usage.when_out", ["provider", "wait", "local"], undefined);
    expect(order()).toEqual(["provider", "wait", "local", "extra"].map((w) => tx(`out.way.${w}`)));
    fireEvent.click(screen.getByRole("button", { name: fmt("out.way.down", { way: tx("out.way.provider") }) }));
    await saved(put, "usage.when_out", ["wait", "provider", "local"], undefined);
  });

  it("does not move the first way up or the last one down", async () => {
    const { put } = show();
    await screen.findByRole("heading", { name: t("out.title") });
    const up = screen.getByRole("button", { name: fmt("out.way.up", { way: tx("out.way.provider") }) });
    const down = screen.getByRole("button", { name: fmt("out.way.down", { way: tx("out.way.extra") }) });
    expect(up.getAttribute("aria-disabled")).toBe("true");
    expect(down.getAttribute("aria-disabled")).toBe("true");
    fireEvent.click(up);
    fireEvent.click(down);
    expect(put).not.toHaveBeenCalled();
  });

  it("keeps the order of a way that is off when another moves, and saves nothing for it", async () => {
    const { put } = show();
    await screen.findByRole("heading", { name: t("out.title") });
    fireEvent.click(screen.getByRole("button", { name: fmt("out.way.up", { way: tx("out.way.extra") }) }));
    expect(put).not.toHaveBeenCalled();
    expect(order()).toEqual(["provider", "local", "extra", "wait"].map((w) => tx(`out.way.${w}`)));
  });

  it("explains each way in one line behind a disclosure", async () => {
    show();
    await screen.findByRole("heading", { name: t("out.title") });
    const details = section().getAllByText(t("out.way.more"));
    expect(details).toHaveLength(4);
    expect(details[0].closest("details")!.open).toBe(false);
    for (const w of ["wait", "local", "provider", "extra"]) expect(section().getByText(tx(`out.way.${w}.hint`))).toBeTruthy();
  });
});

describe("what a project inherits", () => {
  it("shows where each value comes from and goes back to the global one", async () => {
    const { put } = show({}, 7, { "usage.when_out": "project", "usage.local_model": "global" });
    await screen.findByRole("heading", { name: t("out.title") });
    const own = screen.getByRole("group", { name: t("out.ways") });
    expect(within(own).getByText(tx("settings.source.project"))).toBeTruthy();
    fireEvent.click(within(own).getByRole("button", { name: t("settings.useGlobal") }));
    await saved(put, "usage.when_out", null, 7);
    const inherited = screen.getByRole("group", { name: t("out.local") });
    expect(within(inherited).getByText(tx("settings.source.global"))).toBeTruthy();
    expect(within(inherited).queryByRole("button", { name: t("settings.useGlobal") })).toBeNull();
  });

  it("has no way back in the global settings", async () => {
    show({}, undefined, { "usage.when_out": "project" });
    await screen.findByRole("heading", { name: t("out.title") });
    expect(screen.queryByRole("button", { name: t("settings.useGlobal") })).toBeNull();
  });

  it("shows the global value again after going back to it", async () => {
    const { client } = show({}, 7, { "usage.when_out": "project" });
    await screen.findByRole("heading", { name: t("out.title") });
    fireEvent.click(way("local"));
    expect(way("local").getAttribute("aria-checked")).toBe("false");
    vi.spyOn(api, "settings").mockResolvedValue(
      Object.entries(DEFAULTS).map(([k, v]) => set(k, k === "usage.when_out" ? ["extra", "wait"] : v)),
    );
    await act(async () => {
      await client.invalidateQueries({ queryKey: ["settings"] });
    });
    await waitFor(() => expect(order()).toEqual(["extra", "wait", "local", "provider"].map((w) => tx(`out.way.${w}`))));
    expect(way("extra").getAttribute("aria-checked")).toBe("true");
    expect(way("provider").getAttribute("aria-checked")).toBe("false");
  });
});

describe("the roles that follow the ways", () => {
  it("lists them with the starlings first and saves them in that order", async () => {
    const { put } = show();
    await screen.findByRole("heading", { name: t("out.title") });
    const boxes = screen.getAllByRole("checkbox").filter((b) => b.closest(".out-roles"));
    expect(boxes).toHaveLength(11);
    expect(boxes[0]).toBe(screen.getByRole("checkbox", { name: tx("role.starling") }));
    expect((boxes[0] as HTMLInputElement).checked).toBe(true);
    fireEvent.click(screen.getByRole("checkbox", { name: tx("role.integrator") }));
    fireEvent.click(screen.getByRole("checkbox", { name: tx("role.head") }));
    await saved(put, "usage.when_out_roles", ["starling", "head", "integrator"], undefined);
  });

  it("may be left empty", async () => {
    const { put } = show();
    await screen.findByRole("heading", { name: t("out.title") });
    fireEvent.click(screen.getByRole("checkbox", { name: tx("role.starling") }));
    await saved(put, "usage.when_out_roles", [], undefined);
  });
});

describe("the local model", () => {
  it("offers Automatic and the local models, and saves the choice", async () => {
    const { put } = show();
    const select = (await screen.findByRole("combobox", { name: t("out.local") })) as HTMLSelectElement;
    await screen.findByRole("option", { name: "qwen3 27b" });
    expect([...select.options].map((o) => o.textContent)).toEqual([t("out.local.auto"), "qwen3 27b"]);
    expect(select.value).toBe("auto");
    fireEvent.change(select, { target: { value: "ollama:qwen3:27b" } });
    await saved(put, "usage.local_model", "ollama:qwen3:27b", undefined);
  });

  it("says plainly that none is installed", async () => {
    show({}, undefined, {}, asProviders(CLAUDE));
    expect(await screen.findByText(t("out.local.none"))).toBeTruthy();
  });
});

describe("the models of other providers", () => {
  it("says plainly that no other provider is connected", async () => {
    show({}, undefined, {}, asProviders(CLAUDE, OLLAMA));
    expect(await screen.findByText(t("out.other.none"))).toBeTruthy();
    expect(screen.queryByRole("combobox", { name: t("out.other.add") })).toBeNull();
  });

  it("adds models from the connected providers, and orders and removes them", async () => {
    const { put } = show();
    const add = await screen.findByRole("combobox", { name: t("out.other.add") });
    await screen.findByRole("option", { name: "OpenAI: gpt mini" });
    expect(within(add).queryByRole("option", { name: /qwen|Sonnet/ })).toBeNull();
    fireEvent.change(add, { target: { value: "openai:gpt-mini" } });
    await saved(put, "usage.other_models", ["openai:gpt-mini"], undefined);
    fireEvent.change(screen.getByRole("combobox", { name: t("out.other.add") }), { target: { value: "openai:gpt-big" } });
    await saved(put, "usage.other_models", ["openai:gpt-mini", "openai:gpt-big"], undefined);
    fireEvent.click(screen.getByRole("button", { name: fmt("out.other.up", { model: "gpt big" }) }));
    await saved(put, "usage.other_models", ["openai:gpt-big", "openai:gpt-mini"], undefined);
    fireEvent.click(screen.getByRole("button", { name: fmt("out.other.remove", { model: "gpt big" }) }));
    await saved(put, "usage.other_models", ["openai:gpt-mini"], undefined);
  });
});

describe("the extra usage cap", () => {
  it("saves a cap and shows the monthly limit that also holds", async () => {
    const { put } = show();
    const cap = (await screen.findByRole("spinbutton", { name: t("out.extra") })) as HTMLInputElement;
    expect(await screen.findByText(fmt("out.extra.monthly", { cap: usd(300) }))).toBeTruthy();
    expect(screen.getByText(t("out.extra.both"))).toBeTruthy();
    fireEvent.change(cap, { target: { value: "12.5" } });
    fireEvent.blur(cap);
    await saved(put, "usage.extra_cap_usd", 12.5, undefined);
  });

  it("says when there is no monthly limit of real money", async () => {
    show({}, undefined, {}, undefined, 0);
    expect(await screen.findByText(t("out.extra.monthlyOff"))).toBeTruthy();
  });
});

describe("saving from the keyboard", () => {
  const slow = () => {
    let release: () => void = () => {};
    const gate = new Promise<void>((r) => (release = r));
    return { gate, release: () => release() };
  };

  it("keeps the focus on a way after the save, while the settings are read again slowly", async () => {
    const { settings } = show();
    await screen.findByRole("heading", { name: t("out.title") });
    const { gate, release } = slow();
    settings.mockImplementation(async () => {
      await gate;
      return Object.entries(DEFAULTS).map(([k, v]) => set(k, k === "usage.when_out" ? ["provider", "wait"] : v));
    });
    const button = way("local");
    button.focus();
    fireEvent.click(button);
    await waitFor(() => expect(settings).toHaveBeenCalledTimes(2));
    expect(document.activeElement).toBe(button);
    expect(button.getAttribute("aria-disabled")).toBeNull();
    await act(async () => release());
    expect(document.activeElement).toBe(way("local"));
    expect(way("local").getAttribute("aria-checked")).toBe("false");
    expect(order()).toEqual(["provider", "local", "wait", "extra"].map((w) => tx(`out.way.${w}`)));
  });

  it("reads the settings again after a save only while live events are not arriving", async () => {
    useLive.setState({ connected: true });
    const { put, settings } = show();
    await screen.findByRole("heading", { name: t("out.title") });
    fireEvent.click(way("local"));
    await waitFor(() => expect(put).toHaveBeenCalled());
    await act(async () => {});
    expect(settings).toHaveBeenCalledTimes(1);
  });

  it("reads the settings again when the save fails, even with live events", async () => {
    useLive.setState({ connected: true });
    const { put, settings } = show();
    put.mockRejectedValue(new Error("no"));
    await screen.findByRole("heading", { name: t("out.title") });
    fireEvent.click(way("local"));
    await waitFor(() => expect(settings).toHaveBeenCalledTimes(2));
  });
});

describe("the texts of the section", () => {
  it("exist in both languages", () => {
    const keys = [...keysIn("es", "out."), ...keysIn("es", "decision.extra.")];
    expect(keys.length).toBeGreaterThan(30);
    const en = keysIn("en", "out.").concat(keysIn("en", "decision.extra."));
    expect(en.sort()).toEqual(keys.sort());
  });
});
