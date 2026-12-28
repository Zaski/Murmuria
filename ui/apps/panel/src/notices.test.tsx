import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { RouterProvider, createMemoryHistory, createRootRoute, createRouter } from "@tanstack/react-router";
import { cleanup, render } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Decision, Message } from "./api";
import { Notice } from "./Chat";

const TASK = 734;
const DECISION = 912;
const DOC = 581;
const PROVIDER = "Claude AI usage limit reached";
const until = Date.now() + 3 * 3_600_000;
const justNow = Date.now() - 60_000;
const earlier = Date.now() - 5 * 3_600_000;

type Lang = "es" | "en";
type Mods = { n: typeof import("./notices"); i: typeof import("./i18n") };

async function load(l: Lang): Promise<Mods> {
  localStorage.setItem("murmuria.lang", l);
  vi.resetModules();
  const [n, i] = await Promise.all([import("./notices"), import("./i18n")]);
  expect(i.lang).toBe(l);
  return { n, i };
}

/** One sample per notice kind: its body, the line it must read as, and where its button leads. */
function samples({ i }: Mods) {
  const who = (r: string) => i.tx(`role.${r}`);
  const at = i.at;
  const plan = { to: "plan", number: 3, label: i.t("notice.seePlan"), primary: false };
  const toDecisions = { to: "tab", tab: "decisions", label: i.t("msg.toDecisions") };
  return [
    {
      body: `task_done|${TASK}|Calculadora de propinas|murmuria/task-${TASK}`,
      line: i.fmt("notice.task_done", { title: "Calculadora de propinas" }),
      target: { to: "task", id: TASK },
    },
    {
      body: `task_done|${TASK}|Calculadora de propinas|`,
      line: i.fmt("notice.task_done_here", { title: "Calculadora de propinas" }),
      target: { to: "task", id: TASK },
    },
    {
      body: `task_integrated|${TASK}|Calculadora de propinas|abc1234|0`,
      line: i.fmt("notice.task_integrated", { title: "Calculadora de propinas" }),
      target: { to: "task", id: TASK },
    },
    {
      body: `task_integrated|${TASK}|Calculadora de propinas|abc1234|1`,
      line: i.fmt("notice.task_integrated_pushed", { title: "Calculadora de propinas" }),
      target: { to: "task", id: TASK },
    },
    ...["conflict", "checks", "vigia"].map((kind) => ({
      body: `integration_failed|${TASK}|${kind}|Calculadora de propinas`,
      line: i.fmt(`notice.integration_failed.${kind}`, { title: "Calculadora de propinas" }),
      target: { to: "task", id: TASK },
    })),
    {
      body: `integration_failed|${TASK}|conflict|Precios|y más`,
      line: i.fmt("notice.integration_failed.conflict", { title: "Precios/y más" }),
      target: { to: "task", id: TASK },
    },
    {
      body: `integration_failed|${TASK}|something_new|Precios`,
      line: i.fmt("notice.integration_failed", { title: "Precios" }),
      target: { to: "task", id: TASK },
    },
    {
      body: `task_waiting|${TASK}|Precios|${DECISION}`,
      line: i.fmt("notice.task_waiting", { title: "Precios" }),
      target: { to: "decision", id: DECISION },
    },
    { body: `task_waiting|${TASK}|Precios`, line: i.fmt("notice.task_waiting", { title: "Precios" }), target: toDecisions },
    {
      body: `question|${TASK}|${DECISION}|starling|Precios`,
      line: i.fmt("notice.question", { who: who("starling"), title: "Precios" }),
      target: { to: "decision", id: DECISION },
    },
    {
      body: `task_blocked|${TASK}|Precios`,
      line: i.fmt("notice.task_blocked", { title: "Precios" }),
      target: { to: "task", id: TASK },
    },
    {
      body: `shared_left|${TASK}|${DOC}|notes|Precios`,
      line: i.fmt("notice.shared_left", { title: "Precios", folder: "notes" }),
      target: { to: "doc", id: DOC, label: i.t("notice.seeChanges") },
    },
    {
      body: `shared_left|${TASK}|${DOC}|notes`,
      line: i.fmt("notice.shared_left_plain", { folder: "notes" }),
      target: { to: "doc", id: DOC, label: i.t("notice.seeChanges") },
    },
    {
      body: `report|${DOC}|head|Plan de precios`,
      line: i.fmt("notice.report", { who: who("head"), title: "Plan de precios" }),
      target: { to: "doc", id: DOC, label: i.t("notice.readReport") },
    },
    {
      body: `answered|${TASK}|${DECISION}|Euros|Precios`,
      line: i.fmt("notice.answered", { label: "Euros", title: "Precios" }),
      target: { to: "task", id: TASK },
    },
    {
      body: `answered|${TASK}|${DECISION}||Precios`,
      line: i.fmt("notice.answeredNotes", { title: "Precios" }),
      target: { to: "task", id: TASK },
    },
    {
      body: `answered|${TASK}|${DECISION}|Euros`,
      line: i.fmt("notice.answeredPlain", { label: "Euros" }),
      target: { to: "task", id: TASK },
    },
    { body: `answered|${TASK}|${DECISION}|`, line: i.t("notice.answeredNotesPlain"), target: { to: "task", id: TASK } },
    { body: `decision|${DECISION}`, line: i.t("notice.decision"), target: { to: "decision", id: DECISION } },
    ...["own", "clash", "used", "elsewhere"].map((why) => ({
      body: `song_kept|${DECISION}|${why}|Código limpio`,
      line: i.fmt(`notice.song_kept.${why}`, { title: "Código limpio" }),
      target: { to: "decision", id: DECISION },
    })),
    {
      body: `song_kept|${DECISION}|something_new|Código limpio`,
      line: i.fmt("notice.song_kept", { title: "Código limpio" }),
      target: { to: "decision", id: DECISION },
    },
    {
      body: `outage_move|${TASK}|local|claude:sonnet|ollama:qwen3:27b`,
      line: i.fmt("notice.outage_move.local", { to: "qwen3:27b" }),
      target: { to: "task", id: TASK },
    },
    {
      body: `outage_move|${TASK}|provider|claude:sonnet|openai:gpt-mini`,
      line: i.fmt("notice.outage_move.provider", { to: "gpt-mini" }),
      target: { to: "task", id: TASK },
    },
    { body: `outage_move|${TASK}|local||`, line: i.t("notice.outage_move.other"), target: { to: "task", id: TASK } },
    { body: `context_big|${TASK}`, line: i.t("notice.context_big"), target: { to: "task", id: TASK } },
    {
      body: `extra_ask|${DECISION}|5.00`,
      line: i.fmt("notice.extra_ask", { cap: i.usd(5) }),
      target: { to: "decision", id: DECISION },
    },
    { body: `extra_ask|${DECISION}|`, line: i.t("notice.extra_ask_plain"), target: { to: "decision", id: DECISION } },
    {
      body: "extra_spent|40|4.97|5.00",
      line: i.fmt("notice.extra_spent", { spent: i.usd(4.97), cap: i.usd(5) }),
      target: { to: "tab", tab: "usage", label: i.t("notice.toUsage") },
    },
    {
      body: "extra_spent|40||",
      line: i.t("notice.extra_spent_plain"),
      target: { to: "tab", tab: "usage", label: i.t("notice.toUsage") },
    },
    {
      body: `limit|${until}|${PROVIDER}`,
      line: i.fmt("notice.limit", { when: at(until) }),
      target: { to: "tab", tab: "board", label: i.t("notice.toBoard") },
    },
    {
      body: `task_cap|weekly|91|80|${until}`,
      line: i.fmt("notice.task_cap.until", { window: i.t("caps.window.weekly"), cap: 80, when: at(until) }),
      target: { to: "tab", tab: "usage", label: i.t("notice.toUsage") },
    },
    {
      body: "task_cap|five_hour|91|80|0",
      line: i.fmt("notice.task_cap.raise", { window: i.t("caps.window.five_hour"), cap: 80 }),
      target: { to: "tab", tab: "usage", label: i.t("notice.toUsage") },
    },
    {
      body: `lead_cap|weekly|91|80|${until}`,
      line: i.fmt("notice.lead_cap.until", { window: i.t("caps.window.weekly"), cap: 80, when: at(until) }),
      target: { to: "tab", tab: "usage", label: i.t("notice.toUsage") },
    },
    {
      body: "lead_cap|five_hour|91|80|0",
      line: i.fmt("notice.lead_cap.raise", { window: i.t("caps.window.five_hour"), cap: 80 }),
      target: { to: "tab", tab: "usage", label: i.t("notice.toUsage") },
    },
    { body: `lead_limit|${until}|${PROVIDER}`, line: i.fmt("notice.lead_limit_at", { when: at(until) }), target: null },
    // A detected reset or promotion names its window and how many paused tasks it set back to work.
    // The time shows only when it adds something: not for a reset that just happened.
    ...[
      ["reset_used|five_hour", "notice.usage_reset.five_hour"],
      ["reset_used|seven_day", "notice.usage_reset.weekly"],
      ["usage_promotion|seven_day_opus", "notice.usage_promotion.weekly"],
      ["usage_promotion|five_hour", "notice.usage_promotion.five_hour"],
      ["reset_used|limit", "notice.usage_reset.other"],
      ["usage_promotion|something_new", "notice.usage_promotion.other"],
    ].flatMap(([event, key]) =>
      [
        ["0", ""],
        ["1", i.fmt("notice.usage_released.one", { n: 1 })],
        ["3", i.fmt("notice.usage_released.many", { n: 3 })],
      ].flatMap(([n, tail]) =>
        [
          [justNow, ""],
          [earlier, i.whenShort(earlier)],
        ].map(([ms, when]) => ({
          body: `usage_reset|${event}|${ms}|${n}`,
          line: i.fmt(key, { when }) + (tail ? ` ${tail}` : ""),
          target: { to: "tab", tab: "board", label: i.t("notice.toBoard") },
        })),
      ),
    ),
    // A request's plan is where a refused coordination and a veto are seen.
    ...["rumbo", "trina"].map((who) => ({
      body: `fallback|3|${who}|claude-sonnet-5-5|Web de la panadería`,
      line: i.fmt(`notice.fallback.${who}`, { code: "R-3", title: "Web de la panadería" }),
      target: plan,
    })),
    ...["veto", "unjudged"].map((cause) => ({
      body: `vetoed|3|${cause}|Web de la panadería`,
      line: i.fmt(`notice.vetoed.${cause}`, { code: "R-3", title: "Web de la panadería" }),
      target: plan,
    })),
    { body: "lead_failed|boom", line: i.t("notice.lead_failed"), target: null },
    { body: "lead_failed|session", line: i.t("notice.lead_failed.session"), target: null },
    { body: "lead_failed|database", line: i.t("notice.lead_failed.database"), target: null },
    { body: "lead_not_installed", line: i.t("notice.lead_not_installed"), target: null },
  ];
}

const message = (body: string, kind: Message["kind"] = "notice"): Message => ({
  id: 1,
  project_id: 1,
  author: "lead",
  kind,
  body,
  created_at: 0,
});

afterEach(() => {
  localStorage.removeItem("murmuria.lang");
  cleanup();
});

describe("chat notices in Trina's words", () => {
  const lines: Record<Lang, string[]> = { es: [], en: [] };

  for (const l of ["es", "en"] as const) {
    it(`reads every notice kind as one clean line in ${l}, with its button`, async () => {
      const mods = await load(l);
      for (const s of samples(mods)) {
        const m = message(s.body);
        const line = mods.n.noticeText(m);
        expect(line, s.body).toBe(s.line);
        expect(line, s.body).not.toMatch(/[|{}]|notice\.|#\d|\b[a-z]+_[a-z_]+\b/);
        for (const leak of [String(TASK), String(DECISION), String(DOC), PROVIDER, "boom", "murmuria/"]) {
          expect(line, s.body).not.toContain(leak);
        }
        expect(mods.n.noticeTarget(m), s.body).toEqual(s.target);
        lines[l].push(line);
      }
    });
  }

  it("never words a notice the same in both languages", () => {
    expect(lines.es.length).toBe(lines.en.length);
    expect(lines.es.length).toBeGreaterThan(0);
    lines.es.forEach((es, k) => expect(es).not.toBe(lines.en[k]));
  });

  it("keeps the detail for the tooltip and the technical disclosure", async () => {
    const { n, i } = await load("es");
    expect(n.noticeHint(message(`task_done|${TASK}|Precios|murmuria/task-${TASK}`))).toBe(`murmuria/task-${TASK}`);
    expect(n.noticeHint(message(`task_integrated|${TASK}|Precios|abc1234|1`))).toBe("abc1234");
    expect(n.noticeHint(message(`integration_failed|${TASK}|checks|Precios`))).toBe("");
    expect(n.noticeHint(message("task_cap|weekly|91|80|0"))).toBe(
      i.fmt("caps.hold.raise", { window: i.t("caps.window.weekly"), used: 91, cap: 80, when: "" }),
    );
    expect(n.noticeHint(message(`limit|${until}|${PROVIDER}`))).toBe("");
    expect(n.noticeTechnical(message("lead_failed|boom", "error"))).toBe("boom");
    expect(n.noticeTechnical(message("lead_failed|session", "error"))).toBe("");
    expect(n.noticeTechnical(message("lead_failed|database", "error"))).toBe("");
  });

  it("words a reset and a promotion the way the owner reads them", async () => {
    const reset = (kind: string, window: string, released: number) =>
      message(`usage_reset|${kind}|${window}|${justNow}|${released}`);
    const es = await load("es");
    expect(es.n.noticeText(reset("reset_used", "five_hour", 3))).toBe(
      "He visto que tu uso de 5 horas se ha reiniciado (reset gratuito). He retomado 3 tareas en pausa.",
    );
    expect(es.n.noticeText(reset("usage_promotion", "seven_day", 1))).toBe(
      "Tienes más uso disponible esta semana (promoción). He retomado 1 tarea.",
    );
    // With no task to resume the second sentence is left out; an unknown window gets a generic line.
    expect(es.n.noticeText(reset("reset_used", "limit", 0))).toBe("He visto que tu uso se ha reiniciado (reset gratuito).");
    const en = await load("en");
    expect(en.n.noticeText(reset("reset_used", "five_hour", 3))).toBe(
      "I saw your 5-hour usage reset (free reset). I resumed 3 paused tasks.",
    );
    expect(en.n.noticeText(reset("usage_promotion", "seven_day_opus", 1))).toBe(
      "You have more usage available this week (promotion). I resumed 1 paused task.",
    );
    expect(en.n.noticeText(reset("usage_promotion", "whatever", 0))).toBe("You have more usage available (promotion).");
  });

  it("names the time of an older reset, and survives a broken notice", async () => {
    const { n, i } = await load("en");
    const old = n.noticeText(message(`usage_reset|reset_used|five_hour|${earlier}|0`));
    expect(old).toBe(`I saw your 5-hour usage reset${i.whenShort(earlier)} (free reset).`);
    expect(old).toMatch(/ (at|on) \S+/);
    for (const body of ["usage_reset", "usage_reset|", "usage_reset|reset_used|five_hour|x|y"]) {
      expect(n.noticeText(message(body)), body).not.toMatch(/[|{}]|undefined|NaN/);
    }
  });

  it("says that a new version did not make it, and which kind of stop it was", async () => {
    const { n, i } = await load("en");
    expect(n.noticeText(message("update_failed|start|abc1234"))).toBe(i.t("notice.update_failed.start"));
    for (const why of ["build", "trial"])
      expect(n.noticeText(message(`update_failed|${why}|abc1234`))).toBe(i.t("notice.update_failed.build"));
  });

  it("falls back to a plain line, never a code, for what it does not know", async () => {
    const { n, i } = await load("en");
    expect(n.noticeText(message("something_new|1"))).toBe(i.t("msg.info"));
    expect(n.noticeText(message("task_cap|weird"))).toBe(i.t("notice.task_cap"));
    expect(n.noticeText(message("limit|soon|x"))).toBe(i.t("notice.limit_plain"));
  });
});

const decision = (id: number): Decision => ({
  id,
  project_id: 1,
  request_id: null,
  purpose: "",
  basis: "",
  title: "¿Euros?",
  weight: "blocking",
  state: "pending",
  decided_by: null,
  chosen: null,
  group_id: null,
  group_title: null,
  context: "",
  round: 1,
  previous_id: null,
  comment: "",
  feedback_sent_at: null,
  superseded: false,
  asked_by: "starling",
  kind: "technical",
  created_at: 0,
  updated_at: 0,
  summary: "",
  why: "",
  improves: "",
  written_by: "",
  draft: "",
  recommendation: "",
  backlog_id: null,
  options: [],
  blocks: [],
});

/** Render a notice inside a router and a query cache that already holds the project's decisions. */
async function show(ui: ReactNode, decisions: Decision[]) {
  const client = new QueryClient({ defaultOptions: { queries: { staleTime: Infinity, retry: false } } });
  client.setQueryData(["decisions", 1], decisions);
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

describe("a notice's button", () => {
  const hrefs = async (body: string, kind: Message["kind"] = "notice") => {
    const view = await show(<Notice m={message(body, kind)} project={1} times={1} when="now" />, [decision(DECISION)]);
    const out = [...view.container.querySelectorAll("a")].map((a) => a.getAttribute("href"));
    view.unmount();
    return out;
  };

  it("leads to what the notice is about", async () => {
    expect(await hrefs(`task_blocked|${TASK}|Precios`)).toEqual([`/p/1/board?task=${TASK}`]);
    expect(await hrefs(`answered|${TASK}|${DECISION}|Euros|Precios`)).toEqual([`/p/1/board?task=${TASK}`]);
    expect(await hrefs(`task_done|${TASK}|Precios|b`)).toEqual([`/p/1/board?task=${TASK}`]);
    expect(await hrefs(`task_integrated|${TASK}|Precios|abc1234|0`)).toEqual([`/p/1/board?task=${TASK}`]);
    expect(await hrefs(`integration_failed|${TASK}|conflict|Precios`)).toEqual([`/p/1/board?task=${TASK}`]);
    expect(await hrefs(`limit|${until}|${PROVIDER}`)).toEqual(["/p/1/board"]);
    expect(await hrefs(`usage_reset|reset_used|five_hour|${until}|2`)).toEqual(["/p/1/board"]);
    expect(await hrefs("task_cap|weekly|91|80|0")).toEqual(["/p/1/usage"]);
    expect(await hrefs(`outage_move|${TASK}|local|claude:sonnet|ollama:qwen3:27b`)).toEqual([`/p/1/board?task=${TASK}`]);
    expect(await hrefs(`context_big|${TASK}`)).toEqual([`/p/1/board?task=${TASK}`]);
    expect(await hrefs(`extra_ask|${DECISION}|5.00`)).toEqual([`/p/1/decisions/${DECISION}`]);
    expect(await hrefs("extra_spent|40|4.97|5.00")).toEqual(["/p/1/usage"]);
    expect(await hrefs(`report|${DOC}|head|Plan`)).toEqual([`/p/1/docs/${DOC}`]);
    expect(await hrefs(`shared_left|${TASK}|${DOC}|notes|Precios`)).toEqual([`/p/1/docs/${DOC}`]);
    expect(await hrefs(`question|${TASK}|${DECISION}|starling|Precios`)).toEqual([`/p/1/decisions/${DECISION}`]);
    expect(await hrefs(`question|${TASK}|404|starling|Precios`)).toEqual(["/p/1/decisions"]);
    expect(await hrefs(`task_waiting|${TASK}|Precios`)).toEqual(["/p/1/decisions"]);
    expect(await hrefs("fallback|3|rumbo|claude-sonnet-5-5|Precios")).toEqual(["/p/1/requests/3"]);
    expect(await hrefs("fallback|3|trina|claude-sonnet-5-5|Precios")).toEqual(["/p/1/requests/3"]);
    expect(await hrefs("vetoed|3|veto|Precios")).toEqual(["/p/1/requests/3"]);
    expect(await hrefs("vetoed|3|unjudged|Precios")).toEqual(["/p/1/requests/3"]);
  });

  it("is left out where the next step is writing again, right below", async () => {
    expect(await hrefs("lead_failed|boom", "error")).toEqual([]);
    expect(await hrefs(`lead_limit|${until}|${PROVIDER}`)).toEqual([]);
    expect(await hrefs("lead_not_installed")).toEqual([]);
  });

  it("knows when a wait is over, and that every other notice stays true", async () => {
    const { n } = await load("es");
    const past = Date.now() - 60_000;
    const ahead = Date.now() + 60_000;
    for (const body of [`task_cap|weekly|91|80|${past}`, `lead_cap|weekly|91|80|${past}`, `limit|${past}`, `lead_limit|${past}`])
      expect([body, n.isOver(message(body))]).toEqual([body, true]);
    for (const body of [`task_cap|weekly|91|80|${ahead}`, "task_cap|weekly|91|80|0", `limit|${ahead}`, "limit|0", `told|${past}|x|y`])
      expect([body, n.isOver(message(body))]).toEqual([body, false]);
  });
});
