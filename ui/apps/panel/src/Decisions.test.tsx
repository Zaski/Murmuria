import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { RouterProvider, createMemoryHistory, createRootRoute, createRouter } from "@tanstack/react-router";
import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { api, type BacklogEffect, type Decision } from "./api";
import { DecisionPage, draftText } from "./Decisions";
import { t } from "./i18n";

const option = (id: number, label: string, effect: BacklogEffect, cons = "") => ({
  id,
  decision_id: 912,
  label,
  pros: "",
  cons,
  body: "",
  media: "",
  note: "",
  starred: false,
  summary: "",
  recommended: false,
  effect,
});

const decision = (options: Decision["options"], context = ""): Decision => ({
  id: 912,
  project_id: 1,
  title: "Extra usage",
  weight: "normal",
  state: "pending",
  decided_by: null,
  chosen: null,
  group_id: null,
  group_title: null,
  context,
  round: 1,
  previous_id: null,
  comment: "",
  feedback_sent_at: null,
  superseded: false,
  asked_by: "murmuria",
  kind: "cost",
  created_at: 0,
  updated_at: 0,
  summary: "",
  why: "",
  improves: "",
  written_by: "",
  draft: "",
  recommendation: "",
  backlog_id: null,
  request_id: null,
  purpose: "",
  basis: "",
  options,
  blocks: [],
});

async function show(d: Decision) {
  vi.spyOn(api, "decisions").mockResolvedValue([d]);
  vi.spyOn(api, "backlog").mockResolvedValue([]);
  const client = new QueryClient({ defaultOptions: { queries: { staleTime: Infinity, retry: false } } });
  const root = createRootRoute({ component: () => <DecisionPage project={1} id={912} /> });
  const router = createRouter({ routeTree: root, history: createMemoryHistory({ initialEntries: ["/"] }) });
  render(
    <QueryClientProvider client={client}>
      <RouterProvider router={router as never} />
    </QueryClientProvider>,
  );
  await router.load();
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("the two yeses that buy extra usage", () => {
  it("says which yes the first decision is, and shows the cap its context carries", async () => {
    await show(decision([option(1, "Yes, up to $5", "extra_yes", "Spends real money up to $5"), option(2, "No", "extra_no")], "Cap of this project: $5"));
    expect(await screen.findByText(t("decision.extra.first"))).toBeTruthy();
    expect(screen.queryByText(t("decision.extra.second"))).toBeNull();
    expect(screen.getByText("Cap of this project: $5")).toBeTruthy();
    expect(screen.getByText("Spends real money up to $5")).toBeTruthy();
  });

  it("says it is the second yes when the options confirm", async () => {
    await show(decision([option(1, "Yes, confirm", "extra_confirm"), option(2, "No", "extra_no")]));
    expect(await screen.findByText(t("decision.extra.second"))).toBeTruthy();
    expect(screen.queryByText(t("decision.extra.first"))).toBeNull();
  });

  it("says why it is asked now and what settling it gives, and keeps what the agent wrote behind a line", async () => {
    await show({ ...decision([]), why: "The board starts from an old version.", improves: "The board works from the first day.", written_by: "trina", draft: '{"text":"Bring T-6 in first?"}' });
    await screen.findByRole("heading", { name: t("decisions.why") });
    expect(within(screen.getByRole("heading", { name: t("decisions.why") }).closest("section")!).getByText("The board starts from an old version.")).toBeTruthy();
    expect(within(screen.getByRole("heading", { name: t("decisions.improves") }).closest("section")!).getByText("The board works from the first day.")).toBeTruthy();
    expect(screen.getByText("Bring T-6 in first?").closest("details")?.open).toBe(false);
    expect(screen.queryByText(t("decisions.asWritten"))).toBeNull();
  });

  it("says when Trina could not word it, and shows no broken draft", async () => {
    await show({ ...decision([]), written_by: "draft", draft: "{" });
    expect(await screen.findByText(t("decisions.asWritten"))).toBeTruthy();
    expect(screen.queryByText(t("decisions.original"))).toBeNull();
    expect(screen.queryByRole("heading", { name: t("decisions.why") })).toBeNull();
    expect(draftText('{"text":3}')).toBe("");
  });

  it("says nothing on an ordinary decision", async () => {
    await show(decision([option(1, "Go", "go"), option(2, "Stop", "dropped")]));
    await screen.findByRole("heading", { name: "Extra usage" });
    expect(screen.queryByText(t("decision.extra.first"))).toBeNull();
    expect(screen.queryByText(t("decision.extra.second"))).toBeNull();
  });
});
