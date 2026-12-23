// The core's API. Every call goes to the same origin (the core serves the panel; Vite proxies it in development).

export type Project = {
  id: number;
  name: string;
  description: string;
  folder: string | null;
  autorun: boolean;
  archived: boolean;
  created_at: number;
  updated_at: number;
};

export type ProjectSummary = Project & {
  todo: number;
  /** Waiting for the owner's go-ahead (manual mode). */
  proposed: number;
  /** Held by a limit or a cap. */
  paused: number;
  working: number;
  /** Blocked until the owner makes a decision (the decision counts among the pending ones). */
  waiting: number;
  /** Blocked for any other reason. */
  blocked: number;
  done: number;
  pending_decisions: number;
  open_backlog: number;
  last_activity: number;
  lead_busy: boolean;
};

export type Message = {
  id: number;
  project_id: number;
  author: "user" | "lead";
  kind: "text" | "notice" | "error";
  body: string;
  created_at: number;
};

export type TaskState = "todo" | "working" | "blocked" | "paused" | "done" | "cancelled";

export type Task = {
  id: number;
  project_id: number;
  parent_id: number | null;
  title: string;
  objective: string;
  done_when: string;
  request: string;
  state: TaskState;
  stage: string;
  review_round: number;
  outcome: string;
  size: "small" | "normal" | "large";
  branch: string;
  plan: string;
  /** The briefer's brief for the builder; empty when none was made. */
  brief: string;
  /** The department (see people.ts); empty when not said. */
  domain: string;
  created_by: string;
  paused_until: number | null;
  pause_reason: string;
  /** The decision the task waits for, while an agent's question blocks it. */
  blocked_by_decision: number | null;
  created_at: number;
  updated_at: number;
  state_changed_at: number;
  /** What the task's runs added up to so far. */
  usage: UsageTotals;
};

/** What a set of runs added up to, as the core stored it with each run. */
export type UsageTotals = {
  runs: number;
  tokens_in: number;
  tokens_out: number;
  tokens_cache: number;
  cost_usd: number;
  duration_ms: number;
};
export type RoleUsage = UsageTotals & { role: string };
/** A task's runs; its title is empty when the task was deleted. */
export type TaskUsage = UsageTotals & { task_id: number; title: string };
/** A project's usage over a range (`from` inclusive, `to` exclusive, both optional), the costliest first. */
export type UsageSummary = {
  from: number | null;
  to: number | null;
  totals: UsageTotals;
  by_role: RoleUsage[];
  by_task: TaskUsage[];
  /** Whether `series` goes by local clock hours or local days. */
  step: "hour" | "day";
  /** The range bucket by bucket, oldest first, with zeros where nothing ran; empty when there is nothing to draw. */
  series: UsageBucket[];
  /** The totals of the period of the same length right before `from`; null for the whole history. */
  previous: UsageTotals | null;
};
/** What the runs started in `[start, end)` added up to; the first and last buckets are clipped to the range. */
export type UsageBucket = UsageTotals & { start: number; end: number };

export type BacklogKind = "idea" | "improvement" | "bug" | "feature";
export type BacklogState = "proposed" | "open" | "planned" | "done" | "dropped";

export type BacklogEntry = {
  id: number;
  project_id: number;
  kind: BacklogKind;
  title: string;
  details: string;
  state: BacklogState;
  trigger_note: string;
  author: string;
  created_at: number;
  updated_at: number;
  /** The decision on this entry waiting for the owner (its newest round). */
  open_decision_id: number | null;
  /** The latest decision made on this entry: why it changed. */
  last_decision_id: number | null;
};

/** What choosing an option of a backlog decision does to its entry: "" leaves it proposed. */
export type BacklogEffect = "" | "planned" | "dropped";

/** A decision on a proposed entry, already in the owner's language; the core adds the context. */
export type BacklogDecisionRequest = {
  title: string;
  group: string;
  summary: string;
  recommendation: string;
  options: { label: string; summary: string; pros: string; cons: string; recommended: boolean; effect: BacklogEffect }[];
  labels: { kind: string; trigger: string; comments: string; user: string; lead: string };
};

export type BacklogComment = {
  id: number;
  backlog_id: number;
  body: string;
  author: string;
  created_at: number;
};

export type DecisionOption = {
  id: number;
  decision_id: number;
  label: string;
  pros: string;
  cons: string;
  body: string;
  media: string;
  note: string;
  starred: boolean;
  /** The option in one line; body has the detail. */
  summary: string;
  /** The one the asker recommends. */
  recommended: boolean;
  /** What choosing it does to the decision's backlog entry. */
  effect: BacklogEffect;
};

export type Decision = {
  id: number;
  project_id: number;
  title: string;
  weight: string;
  state: "pending" | "decided" | "reopened";
  decided_by: "owner" | "murmuria" | null;
  chosen: number | null;
  group_id: number | null;
  group_title: string | null;
  context: string;
  round: number;
  previous_id: number | null;
  comment: string;
  feedback_sent_at: number | null;
  superseded: boolean;
  asked_by: string;
  kind: DecisionKind;
  created_at: number;
  updated_at: number;
  /** What is at stake, in one sentence; context has the long explanation. */
  summary: string;
  /** Why the recommended option. */
  recommendation: string;
  /** The backlog entry this decision accepts or drops. */
  backlog_id: number | null;
  options: DecisionOption[];
  /** The tasks blocked until this decision is made. */
  blocks: BlockedTask[];
};

export type BlockedTask = { task_id: number; title: string };

export type DecisionKind = "product" | "design" | "technical" | "process" | "cost" | "parity";

export type ProviderLimit = { provider: string; until: number; known: boolean; text: string; since: number };
export type Spend = { used_usd: number; budget_usd: number; used_pct: number | null };
export type Usage = {
  providers: { provider: string; limit: ProviderLimit | null; windows: { five_hour: Spend; weekly: Spend } }[];
  working: number;
  leads: number;
};
export type TaskRun = {
  task_id: number;
  role: string;
  provider: string;
  model: string;
  ok: boolean;
  cost_usd: number;
  started_at: number;
  /** low … max; empty when the CLI chose. */
  effort: string;
  /** "skipped": a review that did not run because its role is switched off. */
  note: string;
};
export type Graph = { dependencies: [number, number][]; runs: TaskRun[] };

/** A lesson of the team memory: only active ones reach the project's agents. */
export type Lesson = {
  id: number;
  project_id: number;
  text: string;
  source_task: number | null;
  created_at: number;
  active: boolean;
};

export type Finding = { severity: "blocking" | "major" | "minor"; text: string };

export type Setting = {
  key: string;
  value: unknown;
  source: "default" | "global" | "project";
  inherited: unknown;
};

export type CapSource =
  | { kind: "product_default" }
  | { kind: "global"; rule: number }
  | { kind: "project"; rule: number }
  | { kind: "temporary"; rule: number; ends_at: number | null; ends_on_event: string | null };

export type Cap = { pct: number; source: CapSource; above_global: boolean; clamped: boolean };

export type UsageOver = { window: string; used_pct: number; cap_pct: number; resumes_at: number | null };
export type WindowUse = {
  window: string;
  budget_usd: number;
  used_usd: number;
  used_pct: number | null;
  cap_pct: number;
  over: UsageOver | null;
  project_usd: number;
};

export class ApiFailure extends Error {
  constructor(
    public status: number,
    public code: string,
    public field: string | null,
    /** The whole error body: some refusals carry their own facts beside the code. */
    public body: Record<string, unknown> = {},
  ) {
    super(code);
  }
}

export type DocKind = "maxim" | "rule" | "report" | "note" | "vision";
export const DOC_KINDS: DocKind[] = ["maxim", "rule", "report", "note", "vision"];

/** A page of the project's documentation. Active maxims and rules reach every agent of the project. */
export type Doc = {
  id: number;
  project_id: number;
  kind: DocKind;
  title: string;
  body: string;
  author: string;
  active: boolean;
  created_at: number;
  updated_at: number;
};

async function call<T>(method: string, path: string, body?: unknown): Promise<T> {
  const res = await fetch(path, {
    method,
    headers: body === undefined ? undefined : { "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  if (!res.ok) {
    const e = await res.json().catch(() => ({}));
    throw new ApiFailure(res.status, e.code ?? "internal", e.field ?? null, e);
  }
  return res.status === 204 ? (undefined as T) : res.json();
}

export const api = {
  projects: () => call<ProjectSummary[]>("GET", "/api/projects"),
  createProject: (p: { name: string; description?: string; folder?: string | null }) =>
    call<Project>("POST", "/api/projects", p),
  messages: (id: number) => call<{ messages: Message[]; lead_busy: boolean }>("GET", `/api/projects/${id}/messages`),
  send: (id: number, text: string) => call<Message>("POST", `/api/projects/${id}/messages`, { text }),
  tasks: (id: number) => call<Task[]>("GET", `/api/projects/${id}/tasks`),
  /** 409 `use_retry` from done or cancelled to todo: a finished task comes back only through `retryTask`. */
  setTaskState: (id: number, state: TaskState) => call<Task>("PATCH", `/api/tasks/${id}`, { state }),
  findings: (id: number) => call<Finding[]>("GET", `/api/tasks/${id}/findings`),
  setAutorun: (id: number, autorun: boolean) => call<Project>("PATCH", `/api/projects/${id}`, { autorun }),
  setArchived: (id: number, archived: boolean) => call<Project>("PATCH", `/api/projects/${id}`, { archived }),
  approveTask: (id: number) => call<Task>("POST", `/api/tasks/${id}/approve`),
  /** Back to building, with the owner's comment as a blocking finding. 409 `task_running` while it runs. */
  rejectTask: (id: number, comment: string) => call<Task>("POST", `/api/tasks/${id}/reject`, { comment }),
  /**
   * Run again from the next round or from round 0, clearing what held the task. 404 `not_found`; 409 `task_running`
   * while it runs or `not_approved` while it waits for the go-ahead; 400 `invalid_json` for a bad body.
   */
  retryTask: (id: number, fromRoundZero = false) =>
    call<Task>("POST", `/api/tasks/${id}/retry`, { from_round_zero: fromRoundZero }),
  /** Delete a task that is not running; what waited for it no longer waits. 409 `task_running` while it runs. */
  deleteTask: (id: number) => call<{ deleted: number }>("DELETE", `/api/tasks/${id}`),
  /** Start a queued task ahead of the queue. A 409 says why not: its `code` and the facts of that reason. */
  runTaskNow: (id: number) => call<Task>("POST", `/api/tasks/${id}/run`),
  graph: (id: number) => call<Graph>("GET", `/api/projects/${id}/graph`),
  usageNow: () => call<Usage>("GET", "/api/usage"),
  panic: () => call<{ stopped: number }>("POST", "/api/panic"),
  backlog: (id: number) => call<BacklogEntry[]>("GET", `/api/projects/${id}/backlog`),
  addBacklog: (id: number, e: { kind: BacklogKind; title: string; details: string; trigger_note: string }) =>
    call<BacklogEntry>("POST", `/api/projects/${id}/backlog`, e),
  updateBacklog: (id: number, patch: Partial<Pick<BacklogEntry, "kind" | "title" | "details" | "state" | "trigger_note">>) =>
    call<BacklogEntry>("PATCH", `/api/backlog/${id}`, patch),
  backlogComments: (id: number) => call<BacklogComment[]>("GET", `/api/backlog/${id}/comments`),
  addBacklogComment: (id: number, body: string) =>
    call<BacklogComment>("POST", `/api/backlog/${id}/comments`, { body }),
  /** Opens the decision that accepts or drops a proposed entry, or gives back the one already open. */
  decideBacklog: (id: number, d: BacklogDecisionRequest) => call<Decision>("POST", `/api/backlog/${id}/decision`, d),
  lessons: (id: number) => call<Lesson[]>("GET", `/api/projects/${id}/lessons`),
  setLesson: (lesson: number, active: boolean) => call<Lesson>("PATCH", `/api/lessons/${lesson}`, { active }),
  decisions: (id: number) => call<Decision[]>("GET", `/api/projects/${id}/decisions`),
  /** `byMurmuria`: the owner leaves it to Murmuria's deciders, so the recommendation stands as theirs. */
  choose: (decision: number, option: number, byMurmuria = false) =>
    call<Decision>("POST", `/api/decisions/${decision}/choose`, { option_id: option, by_murmuria: byMurmuria }),
  comment: (decision: number, comment: string) => call<Decision>("PATCH", `/api/decisions/${decision}`, { comment }),
  feedback: (decision: number) => call<Decision>("POST", `/api/decisions/${decision}/feedback`),
  patchOption: (option: number, patch: { starred?: boolean; note?: string }) =>
    call<DecisionOption>("PATCH", `/api/decision-options/${option}`, patch),
  mediaUrl: (project: number, path: string) => `/api/projects/${project}/media?path=${encodeURIComponent(path)}`,
  settings: (project?: number) =>
    call<Setting[]>("GET", project ? `/api/settings?project_id=${project}` : "/api/settings"),
  putSetting: (key: string, value: unknown, project?: number) =>
    call<void>("PUT", "/api/settings", { key, value, project_id: project ?? null }),
  usageSummary: (id: number, from?: number, to?: number) => {
    const q = new URLSearchParams();
    if (from !== undefined) q.set("from", String(from));
    if (to !== undefined) q.set("to", String(to));
    const qs = q.toString();
    return call<UsageSummary>("GET", `/api/projects/${id}/usage/summary${qs ? `?${qs}` : ""}`);
  },
  usage: (id: number) => call<{ weekly: WindowUse; five_hour: WindowUse }>("GET", `/api/projects/${id}/usage`),
  /** The id of the project's latest run (0 without runs): it changes whenever a run is recorded. */
  usageVersion: (id: number) => call<{ version: number }>("GET", `/api/projects/${id}/usage/version`),
  docs: (id: number) => call<Doc[]>("GET", `/api/projects/${id}/docs`),
  addDoc: (id: number, d: { kind: DocKind; title: string; body?: string }) =>
    call<Doc>("POST", `/api/projects/${id}/docs`, d),
  patchDoc: (doc: number, p: Partial<Pick<Doc, "kind" | "title" | "body" | "active">>) =>
    call<Doc>("PATCH", `/api/docs/${doc}`, p),
  deleteDoc: (doc: number) => call<void>("DELETE", `/api/docs/${doc}`),
  caps: (id: number) => call<{ weekly: Cap; five_hour: Cap }>("GET", `/api/projects/${id}/caps`),
};
