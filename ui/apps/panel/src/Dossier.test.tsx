import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { api, type DossierRow } from "./api";
import { Dossier } from "./Dossier";
import { fmt, num, t, tx } from "./i18n";
import { modelName } from "./registry";

const row = (run_id: number, over: Partial<DossierRow> = {}): DossierRow => ({
  run_id,
  started_at: 1_700_000_000_000 + run_id,
  task_id: 4,
  task_title: "Cache it",
  order_code: "",
  role: "head",
  member: null,
  department: "engineering",
  head: "Bit",
  specialty: "",
  specialty_name: "",
  provider: "claude",
  model: "opus",
  effort: "high",
  songs: [],
  brief_chars: 900,
  passed_chars: 0,
  tokens_read: 100,
  tokens_out: 7,
  cost_usd: 0.12,
  paid_usd: 0,
  duration_ms: 2500,
  ok: true,
  outcome: "",
  escalated_from: "",
  rerouted_from: "",
  context_warning: null,
  ...over,
});

const rows = [
  row(1),
  row(2, { role: "starling", order_code: "W-4.1", model: "sonnet", brief_chars: 500, passed_chars: 120, songs: ["Clean code"] }),
  row(3, { role: "starling", order_code: "W-4.2", member: 2, model: "opus", ok: false, outcome: "limit" }),
];

function show(ui: React.ReactNode) {
  const client = new QueryClient({ defaultOptions: { queries: { staleTime: Infinity, retry: false } } });
  return render(<QueryClientProvider client={client}>{ui}</QueryClientProvider>);
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("the dossier", () => {
  it("shows one row per call, with who, the model and what each was given", async () => {
    vi.spyOn(api, "departments").mockResolvedValue({ exposed: true, request: 0, departments: [] });
    const ask = vi.spyOn(api, "taskDossier").mockResolvedValue(rows);
    show(<Dossier project={1} of={{ task: 4 }} />);
    await waitFor(() => expect(document.querySelectorAll("tr.dossier-row")).toHaveLength(3));
    expect(ask).toHaveBeenCalledWith(1, 4);
    const lines = Array.from(document.querySelectorAll("tr.dossier-row"));
    expect(lines[1].textContent).toContain("W-4.1");
    expect(lines[1].textContent).toContain(modelName("sonnet"));
    expect(lines[1].textContent).toContain(tx("effort.word.high"));
    expect(lines[1].textContent).toContain("500");
    expect(lines[1].textContent).toContain("120");
    expect(lines[2].textContent).toContain(t("dossier.callFailed"));
  });

  it("signs a starling call that was passed too much with Cifra, and puts the numbers behind the row", async () => {
    vi.spyOn(api, "departments").mockResolvedValue({ exposed: true, request: 0, departments: [] });
    const warning = { chars: 15_000, threshold: 12_000, block: "input", name: "O-3 Notes", block_chars: 14_000 };
    vi.spyOn(api, "taskDossier").mockResolvedValue([
      row(1),
      row(2, { role: "starling", order_code: "W-4.1", passed_chars: 15_000, context_warning: warning }),
    ]);
    show(<Dossier project={1} of={{ task: 4 }} />);
    await waitFor(() => expect(document.querySelectorAll("tr.dossier-row")).toHaveLength(2));
    const [head, starling] = Array.from(document.querySelectorAll("tr.dossier-row")) as HTMLElement[];
    expect(within(starling).getByText(t("dossier.contextWarn"))).toBeTruthy();
    expect(within(head).queryByText(t("dossier.contextWarn"))).toBeNull();
    // The numbers wait behind the row until it is opened.
    expect(document.querySelector("tr.dossier-more")).toBeNull();
    fireEvent.click(starling);
    const more = document.querySelector("tr.dossier-more") as HTMLElement;
    expect(within(more).getByText(t("dossier.d.contextWarn"))).toBeTruthy();
    expect(within(more).getByText(fmt("dossier.contextWarn.over", { n: num(15_000), limit: num(12_000) }))).toBeTruthy();
    expect(within(more).getByText(fmt("dossier.contextWarn.block", { name: "O-3 Notes", n: num(14_000) }))).toBeTruthy();
  });

  it("opens the rest of a call without closing it again when the list refreshes", async () => {
    vi.spyOn(api, "departments").mockResolvedValue({ exposed: true, request: 0, departments: [] });
    vi.spyOn(api, "taskDossier").mockResolvedValue(rows);
    show(<Dossier project={1} of={{ task: 4 }} />);
    await waitFor(() => expect(document.querySelectorAll("tr.dossier-row")).toHaveLength(3));
    const second = document.querySelectorAll("tr.dossier-row")[1] as HTMLElement;
    expect(second.getAttribute("aria-expanded")).toBe("false");
    fireEvent.click(second);
    const more = document.querySelector("tr.dossier-more") as HTMLElement;
    expect(within(more).getByText("Clean code")).toBeTruthy();
    expect(within(more).getByText(t("dossier.d.passed"))).toBeTruthy();
    expect(second.getAttribute("aria-expanded")).toBe("true");
    // The key opens it too, and a second press closes it.
    fireEvent.keyDown(second, { key: "Enter" });
    expect(document.querySelector("tr.dossier-more")).toBeNull();
  });

  it("asks for a request's calls when it is of a request, and says so when there are none", async () => {
    vi.spyOn(api, "departments").mockResolvedValue({ exposed: true, request: 0, departments: [] });
    const ask = vi.spyOn(api, "requestDossier").mockResolvedValue([]);
    show(<Dossier project={1} of={{ request: 14 }} />);
    expect(await screen.findByText(t("dossier.empty"))).toBeTruthy();
    expect(ask).toHaveBeenCalledWith(1, 14);
  });
});
