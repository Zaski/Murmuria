import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { RouterProvider, createMemoryHistory, createRootRoute, createRouter } from "@tanstack/react-router";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ApiFailure, api, type Decision, type DirectionBrief, type PlanView, type RequestState, type RequestSummary } from "./api";
import { tone } from "./Chat";
import { noticeTarget, noticeText } from "./notices";
import { quickAnswers } from "./Decisions";
import { fmt, t, tx, txIn } from "./i18n";
import { kickoffOptions, memberName, pct, planLine, PlanPage, stateTone } from "./Plan";
import { PlanLine } from "./Receipt";

const summary = (over: Partial<RequestSummary> = {}): RequestSummary => ({
  id: 7,
  number: 3,
  code: "R-3",
  title: "bakery site with a shop",
  owner_title: "Web de la panadería",
  state: "kickoff",
  message_id: 41,
  points: 3,
  linked: 3,
  open: 1,
  created_at: 0,
  direction: null,
  ...over,
});

const brief = (over: Partial<DirectionBrief> = {}): DirectionBrief => ({
  version: 1,
  state: "kickoff",
  size: "project",
  types: ["web"],
  coordination: "relay",
  template: "web",
  departments: ["uiux", "engineering"],
  week_pct: 12,
  fits: true,
  kickoff_decision: 90,
  task_count: 2,
  tasks_done: 0,
  owner_summary: "Una web con tienda.",
  ...over,
});

const plan = (over: Partial<PlanView> = {}): PlanView => ({
  id: 5,
  request_id: 7,
  number: 3,
  version: 1,
  state: "kickoff",
  size: "project",
  types: ["web"],
  criticality: "normal",
  template: "web",
  coordination: "relay",
  council_rounds: 0,
  consulted: false,
  needs_owner: false,
  summary: "A bakery site with a shop.",
  owner_summary: "Una web con tienda para la panadería, fácil de llevar.",
  estimate: {
    usd: 6.25,
    spent_usd: 0.25,
    basis: "defaults",
    week_budget_usd: 50,
    week_pct: 12.5,
    used_pct: 20,
    left_pct: 80,
    fits: true,
  },
  kickoff: true,
  decision_id: 90,
  uncovered: [],
  unsettled: [],
  owner_note: "",
  team: [
    {
      department: "uiux",
      position: 1,
      state: "convened",
      from_template: true,
      why: "A non-technical user must run it",
      owner_why: "Tu madre la tiene que llevar",
      points: ["R3.3"],
      assignment: "Design screens a non-technical person can run",
      context: "The owner's mother runs the shop day to day",
      dismissed_at: null,
      name: "UI/UX",
      head: "Paleta",
      portrait: null,
    },
    {
      department: "engineering",
      position: 2,
      state: "convened",
      from_template: true,
      why: "Build it",
      owner_why: "Construye la web y la tienda",
      points: ["R3.1", "R3.2"],
      assignment: "Build the site and the shop",
      context: "A small bakery",
      dismissed_at: null,
      name: "Engineering",
      head: "Bit",
      portrait: null,
    },
    {
      department: "art",
      position: 3,
      state: "left_out",
      from_template: false,
      why: "No artwork asked",
      owner_why: "No pediste ilustraciones",
      points: [],
      assignment: "",
      context: "",
      dismissed_at: null,
      name: "Art",
      head: "Lienzo",
      portrait: null,
    },
  ],
  tasks: [
    {
      position: 1,
      department: "uiux",
      title: "Pantallas sencillas",
      objective: "Design",
      done_when: "Drawn",
      size: "normal",
      after: [],
      task_id: null,
      task_state: null,
      task_stage: null,
    },
  ],
  council: [],
  consults: [],
  decisions: [
    {
      id: 80,
      title: "Con qué se cobra",
      summary: "Cómo pagan los clientes",
      state: "decided",
      decided_by: "owner",
      basis: "alone",
      chosen_label: "Bizum",
      recommended_label: "Stripe",
      revoked: true,
    },
  ],
  created_at: 0,
  updated_at: 0,
  ...over,
});

const kickoffDecision = (over: Partial<Decision> = {}): Decision => ({
  id: 90,
  project_id: 1,
  title: "Web de la panadería",
  weight: "normal",
  state: "pending",
  decided_by: null,
  chosen: null,
  group_id: 1,
  group_title: "R-3 Web de la panadería",
  context: "",
  round: 1,
  previous_id: null,
  comment: "",
  feedback_sent_at: null,
  superseded: false,
  asked_by: "direction",
  kind: "process",
  created_at: 0,
  updated_at: 0,
  summary: "Una web con tienda.",
  why: "",
  improves: "",
  written_by: "",
  draft: "",
  recommendation: "El plan cubre todos los puntos del encargo dentro del uso de la semana.",
  backlog_id: null,
  request_id: 7,
  purpose: "kickoff",
  basis: "",
  options: [
    { id: 91, decision_id: 90, label: "Adelante", pros: "", cons: "", body: "", media: "", note: "", starred: false, summary: "", recommended: true, effect: "go" },
    { id: 92, decision_id: 90, label: "No seguir", pros: "", cons: "", body: "", media: "", note: "", starred: false, summary: "", recommended: false, effect: "dropped" },
  ],
  blocks: [],
  ...over,
});

async function show(ui: ReactNode) {
  const client = new QueryClient({ defaultOptions: { queries: { staleTime: Infinity, retry: false } } });
  const root = createRootRoute({ component: () => <>{ui}</> });
  const router = createRouter({ routeTree: root, history: createMemoryHistory({ initialEntries: ["/"] }) });
  const view = render(
    <QueryClientProvider client={client}>
      <RouterProvider router={router as never} />
    </QueryClientProvider>,
  );
  await router.load();
  return view;
}

function serve(p: PlanView | null, state: RequestState = p?.state ?? "planning", decisions: Decision[] = [kickoffDecision()]) {
  vi.spyOn(api, "plan").mockResolvedValue({ state, plan: p });
  vi.spyOn(api, "requests").mockResolvedValue([summary({ state, direction: p ? brief({ state: p.state }) : null })]);
  vi.spyOn(api, "decisions").mockResolvedValue(decisions);
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("the kickoff page", () => {
  it("puts the recommendation first, then the cost, then go ahead or not", async () => {
    serve(plan());
    const { container } = await show(<PlanPage project={1} number={3} />);
    await screen.findByText(t("plan.kickoff.title"));
    expect(screen.getByRole("heading", { level: 2 }).textContent).toBe("Web de la panadería");
    expect(await screen.findByText(kickoffDecision().recommendation)).toBeTruthy();
    expect(screen.getByText(fmt("plan.estimate.week", { pct: "13" }))).toBeTruthy();
    expect(screen.getByRole("status").textContent).toContain(t("plan.state.kickoff"));
    // The recommendation comes before the answers, and the answers before the rest of the plan.
    const html = container.innerHTML;
    expect(html.indexOf(kickoffDecision().recommendation)).toBeLessThan(html.indexOf(t("plan.kickoff.go")));
    expect(html.indexOf(t("plan.kickoff.go"))).toBeLessThan(html.indexOf(t("plan.team")));
    const choose = vi.spyOn(api, "choose").mockResolvedValue(kickoffDecision({ state: "decided", chosen: 91 }));
    fireEvent.click(screen.getByRole("button", { name: new RegExp(t("plan.kickoff.go")) }));
    await waitFor(() => expect(choose).toHaveBeenCalledWith(90, 91));
  });

  it("does not go on with one click", async () => {
    serve(plan());
    await show(<PlanPage project={1} number={3} />);
    const choose = vi.spyOn(api, "choose").mockResolvedValue(kickoffDecision({ state: "decided", chosen: 92 }));
    fireEvent.click(await screen.findByRole("button", { name: new RegExp(t("plan.kickoff.drop")) }));
    await waitFor(() => expect(choose).toHaveBeenCalledWith(90, 92));
  });

  it("asks for another plan only with a comment, which goes with it", async () => {
    serve(plan());
    await show(<PlanPage project={1} number={3} />);
    const again = await screen.findByRole("button", { name: new RegExp(t("plan.kickoff.again")) });
    expect((again as HTMLButtonElement).disabled).toBe(true);
    const comment = vi.spyOn(api, "comment").mockResolvedValue(kickoffDecision({ comment: "Sin tienda" }));
    const feedback = vi.spyOn(api, "feedback").mockResolvedValue(kickoffDecision({ feedback_sent_at: 1 }));
    fireEvent.change(screen.getByLabelText(t("plan.kickoff.comment")), { target: { value: " Sin tienda por ahora " } });
    fireEvent.click(again);
    await waitFor(() => expect(feedback).toHaveBeenCalledWith(90));
    expect(comment).toHaveBeenCalledWith(90, "Sin tienda por ahora");
    expect(comment.mock.invocationCallOrder[0]).toBeLessThan(feedback.mock.invocationCallOrder[0]);
  });

  it("says when the plan does not fit the week", async () => {
    serve(plan({ estimate: { ...plan().estimate, week_pct: 125, left_pct: 80, fits: false } }));
    await show(<PlanPage project={1} number={3} />);
    expect(await screen.findByText(new RegExp(t("plan.estimate.over")))).toBeTruthy();
    expect(screen.getByText(fmt("plan.estimate.week", { pct: "125" })).className).toContain("bad");
  });
});

describe("a plan under way", () => {
  it("shows who works, what each head was told behind its fold, the tasks and the choices to review", async () => {
    serve(plan({ state: "filed", kickoff: false, decision_id: null }));
    await show(<PlanPage project={1} number={3} />);
    await screen.findByText(t("plan.team"));
    expect(screen.queryByText(t("plan.kickoff.title"))).toBeNull();
    expect(screen.getByText(tx("plan.coordination.relay"))).toBeTruthy();
    expect(screen.queryByText("Build the site and the shop")).toBeNull();
    fireEvent.click(screen.getByText(memberName({ department: "engineering", name: "Engineering" })));
    expect(screen.getByText("Build the site and the shop")).toBeTruthy();
    expect(screen.getByText("R3.1, R3.2")).toBeTruthy();
    // Those left out sit behind a fold.
    expect(screen.getByText(new RegExp(t("plan.leftOut"))).closest("details")?.open).toBe(false);
    expect(screen.getByText("Pantallas sencillas")).toBeTruthy();
    expect(screen.getByText(t("plan.task.notFiled"))).toBeTruthy();
    const choice = screen.getByText("Con qué se cobra").closest("a")!;
    expect(choice.getAttribute("href")).toBe("/p/1/decisions/80");
    expect(choice.textContent).toContain("Bizum");
    expect(choice.textContent).toContain(t("plan.decision.revoked"));
  });

  it("says how each task stands with a word for one task", async () => {
    const [one] = plan({}).tasks;
    const at = (position: number, task_state: "done" | "cancelled") => ({ ...one, position, title: `T${position}`, task_id: position, task_state });
    serve(plan({ state: "filed", kickoff: false, decision_id: null, tasks: [at(1, "done"), at(2, "cancelled")] }));
    await show(<PlanPage project={1} number={3} />);
    expect((await screen.findByText("T1")).closest("a")?.textContent).toContain(t("state.done"));
    expect(screen.getByText("T2").closest("a")?.textContent).toContain(t("state.cancelled"));
  });

  it("shows the council's rounds with their evidence and rulings", async () => {
    serve(
      plan({
        state: "filed",
        council_rounds: 2,
        council: [
          { round: 1, department: "uiux", agreed: false, objection: "Too many screens", evidence: "R3.3", change: "Fewer", ruling: "accepted", reason: "fair" },
          { round: 2, department: "uiux", agreed: true, objection: "", evidence: "", change: "", ruling: "", reason: "" },
        ],
      }),
    );
    await show(<PlanPage project={1} number={3} />);
    expect(await screen.findByText(fmt("plan.council", { n: 2 }))).toBeTruthy();
    expect(screen.getByText(fmt("plan.council.round", { n: 2 }))).toBeTruthy();
    expect(screen.getByText(tx("plan.ruling.accepted"))).toBeTruthy();
  });

  it("while the first plan is being made, says so", async () => {
    serve(null, "planning");
    await show(<PlanPage project={1} number={3} />);
    expect((await screen.findByRole("status")).textContent).toContain(t("plan.state.planning"));
  });

  it("for a request Vigía stopped before any plan, says what that means and leads to the vetoes", async () => {
    serve(null, "vetoed");
    await show(<PlanPage project={1} number={3} />);
    expect((await screen.findByRole("status")).textContent).toContain(t("plan.state.vetoed"));
    const stopped = screen.getByRole("region", { name: t("plan.stopped.title") });
    expect(stopped.textContent).toContain(t("plan.stopped.why"));
    const link = screen.getByRole("link", { name: new RegExp(t("plan.stopped.toVetoes")) });
    expect(link.getAttribute("href")).toBe("/p/1/settings#vetoes");
    // The same state is given to a request Vigía could not judge, so its words never say the owner vetoed it.
    for (const l of ["es", "en"] as const) {
      expect(txIn(l, "plan.state.vetoed")).not.toMatch(/por ti|by you/i);
      expect(txIn(l, "plan.stopped.why")).toMatch(/Vigía/);
    }
  });

  it("shows nothing of a stop on a plan Vigía let through", async () => {
    serve(plan());
    await show(<PlanPage project={1} number={3} />);
    await screen.findByText(t("plan.kickoff.title"));
    expect(screen.queryByText(t("plan.stopped.title"))).toBeNull();
  });

  it("says when the request does not exist", async () => {
    vi.spyOn(api, "plan").mockRejectedValue(new ApiFailure(404, "not_found", null));
    vi.spyOn(api, "requests").mockResolvedValue([]);
    await show(<PlanPage project={1} number={9} />);
    expect(await screen.findByText(t("plan.missing"))).toBeTruthy();
  });
});

describe("the plan in words", () => {
  it("finds the kickoff's two answers and the quick answers agree", () => {
    const d = kickoffDecision();
    expect(kickoffOptions(d).go?.id).toBe(91);
    expect(kickoffOptions(d).drop?.id).toBe(92);
    expect(kickoffOptions(undefined)).toEqual({ go: undefined, drop: undefined });
    const q = quickAnswers(d);
    expect([q.accept?.id, q.decline?.id]).toEqual([91, 92]);
  });

  it("words the state, the progress and the shares", () => {
    expect(planLine("planning", null)).toBe(t("plan.state.planning"));
    expect(planLine("filed", brief({ state: "filed", tasks_done: 1 }))).toBe(
      `${t("plan.state.filed")}, ${fmt("plan.progress", { done: 1, n: 2 })}`,
    );
    expect(stateTone("kickoff")).toBe("warn");
    expect(stateTone("done")).toBe("ok");
    expect([pct(12.4), pct(0.25), pct(0)]).toEqual(["12", "0.3", "0"]);
    expect(memberName({ department: "mine", name: "Mi departamento" })).toBe("Mi departamento");
  });
});

describe("Project direction in the chat", () => {
  const notices = [
    "kickoff|3|90|Web | con tienda",
    "budget_warn|3|90|125|Web de la panadería",
    "replanned|3|2|Web de la panadería",
    "direction_failed|3|Web de la panadería",
    "budget_over|3|Web de la panadería",
    "replan_vetoed|3|veto|Web de la panadería",
    "fallback|3|rumbo|Modelo libre|Web de la panadería",
    "fallback|3|trina|Modelo libre|Web de la panadería",
    "replan_vetoed|3|unjudged|Web de la panadería",
    "vetoed|3|veto|Web de la panadería",
    "vetoed|3|unjudged|Web de la panadería",
  ];

  it("words each notice with the request's title and links to its plan", () => {
    for (const body of notices) {
      const text = noticeText({ body });
      const code = body.split("|")[0];
      expect(text, body).not.toBe(`notice.${code}`);
      expect(text, body).toMatch(/Web/);
      expect(text, body).not.toMatch(/[{}#]|\|(?! con)/);
      expect(noticeTarget({ body }), body).toMatchObject({ to: "plan", number: 3 });
    }
    expect(noticeText({ body: notices[1] })).toContain("125");
    expect(noticeText({ body: notices[6] })).toContain("Rumbo");
    expect(noticeText({ body: notices[7] })).toContain("Trina");
    expect(noticeText({ body: notices[6] })).not.toBe(noticeText({ body: notices[7] }));
    expect(noticeText({ body: notices[5] })).not.toBe(noticeText({ body: notices[8] }));
    expect(noticeTarget({ body: "task_done|3|x|y" })).not.toMatchObject({ to: "plan" });
    const m = (body: string) => ({ author: "lead" as const, kind: "notice" as const, body });
    expect(tone(m(notices[0]))).toBe("ask");
    expect(tone(m(notices[1]))).toBe("ask");
    expect(tone(m(notices[3]))).toBe("problem");
    expect(tone(m(notices[5]))).toBe("problem");
    expect(tone(m(notices[6]))).toBe("info");
    expect(tone(m(notices[2]))).toBe("info");
  });

  it("tells a vetoed request from one Vigía could not judge, and says what to do with each", () => {
    const veto = "vetoed|3|veto|Web de la panadería";
    const unjudged = "vetoed|3|unjudged|Web de la panadería";
    expect(noticeText({ body: veto })).toBe(fmt("notice.vetoed.veto", { code: "R-3", title: "Web de la panadería" }));
    expect(noticeText({ body: unjudged })).toBe(fmt("notice.vetoed.unjudged", { code: "R-3", title: "Web de la panadería" }));
    expect(noticeText({ body: veto })).toContain("R-3");
    // Both lead to the request's plan, where its state says Vigía stopped it and the way on is to the vetoes.
    for (const body of [veto, unjudged]) {
      expect(noticeTarget({ body })).toEqual({ to: "plan", number: 3, label: t("notice.seePlan"), primary: false });
    }
    const m = (body: string) => ({ author: "lead" as const, kind: "notice" as const, body });
    expect(tone(m(veto))).toBe("problem");
    expect(tone(m(unjudged))).toBe("problem");
    expect(stateTone("vetoed")).toBe("warn");
  });

  it("has every notice in both languages, plainly", () => {
    const codes = [
      "kickoff",
      "budget_warn",
      "replanned",
      "direction_failed",
      "budget_over",
      "vetoed.veto",
      "vetoed.unjudged",
      "replan_vetoed.veto",
      "replan_vetoed.unjudged",
      "fallback.rumbo",
      "fallback.trina",
      "seePlan",
      "thisRequest",
      "decideKickoff",
    ];
    for (const code of codes) {
      const es = txIn("es", `notice.${code}`);
      const en = txIn("en", `notice.${code}`);
      expect(es).not.toBe(`notice.${code}`);
      expect(en).not.toBe(es);
      for (const s of [es, en]) {
        expect(s).not.toMatch(/\||#\d|[a-z]+_[a-z]+|·/);
        expect(s.replace(/\{(title|pct|model|code)\}/g, "")).not.toMatch(/[{}]/);
      }
    }
  });

  it("shows under the receipt where the request stands, with a button to its plan", async () => {
    await show(<PlanLine project={1} summary={summary({ direction: brief() })} />);
    expect(screen.getByText(t("plan.state.kickoff"), { exact: false })).toBeTruthy();
    const link = screen.getByRole("link", { name: new RegExp(t("notice.decideKickoff")) });
    expect(link.getAttribute("href")).toBe("/p/1/requests/3");
    cleanup();
    await show(<PlanLine project={1} summary={summary({ state: "received" })} />);
    expect(screen.getByText(t("receipt.waiting"))).toBeTruthy();
    expect(screen.queryByRole("link")).toBeNull();
  });
});
