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

/** A prototype gets features to see and use soon, reviewed once each; a product, every order with the whole care. */
export type Phase = "prototype" | "product";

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

/** How the starlings of a work order work together; only `solo` runs today. */
export type Formation = "solo" | "parallel" | "chorus" | "debate" | "relay";

/** A work order: what a department head wrote for its starlings, one per task that is not a piece. */
export type WorkOrder = {
  task_id: number;
  /** W-<piece>.<n>, the order's name in the plan and the history. */
  code: string;
  piece_id: number;
  batch: number;
  position: number;
  specialty: string;
  starlings: number;
  formation: Formation;
  rounds: number;
  /** A model ref: `opus`, `claude-opus-5-5` or `ollama:qwen3.8:27b`. */
  model: string;
  effort: string;
  location: "local" | "remote";
  unrestricted: boolean;
  /** Song refs, `<department>.<song key>`, as the songs library names them. */
  songs: string[];
  files: string[];
  /** Only when it changes how the work is done. */
  why: string;
  /** A change edits the project; a report is a text the later orders build on. */
  delivers: "change" | "report";
  /** What a report said, once it did. */
  delivery: string;
  /** What the code corrected in the head's order. */
  note: string;
  /** The name of the head who wrote it. */
  head: string;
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
  /** For a piece, what its head said of the work orders it wrote; empty before that. */
  plan: string;
  /** The key of the department that owns it (see Department); empty when not said. */
  department: string;
  created_by: string;
  paused_until: number | null;
  pause_reason: string;
  /** The decision the task waits for, while an agent's question blocks it. */
  blocked_by_decision: number | null;
  /** Where its finished work is on its way to the main branch: empty, pending, integrated, failed or kept. */
  integration: "" | "pending" | "integrated" | "failed" | "kept";
  /** The commit that moved the main branch, once integrated. */
  main_sha: string;
  /** The phase this piece is worked in; empty follows its project's. */
  phase: Phase | "";
  created_at: number;
  updated_at: number;
  state_changed_at: number;
  /** The order fields of a work order; null for a piece or any other task. */
  order: WorkOrder | null;
  /** What the task's runs added up to so far. */
  usage: UsageTotals;
};

/** The one state of a feature, as the core works it out. */
export type CardState = "running" | "needs_you" | "next" | "waiting" | "paused" | "done" | "dropped";
export type CardReason = "none" | "your_answer" | "your_go" | "another_piece" | "usage_limit" | "project_cap" | "you_asked" | "failure" | "machine";

/** A message between the parts of Murmuria: closed fields, and the words that came with them. */
export type Said = {
  id: number;
  task_id: number | null;
  decision_id: number | null;
  kind: string;
  version: number;
  sender: string;
  recipient: string;
  fields: Record<string, string | number>;
  content: string;
  reply_to: number | null;
  created_at: number;
};
export type Leg = "todo" | "part" | "now" | "done";
export type Way = { plan: Leg; build: Leg; quality: Leg; security: Leg; told: Leg };
export type OrderCard = {
  id: number;
  code: string;
  title: string;
  state: CardState;
  stage: string;
  specialty: string;
  starlings: number;
  model: string;
  songs: string[];
  /** How many times each check went over it. */
  passes: { built: number; head: number; quality: number; security: number };
  cost_usd: number;
};
/** A feature on the owner's board: everything it shows, in the owner's words where somebody wrote them. */
export type OwnerCard = {
  id: number;
  title: string;
  summary: string;
  /** Once it is finished, how the owner sees it or tries it, and the page of the panel it is on, if any. */
  how: string;
  screen: "" | "today" | "chat" | "decisions" | "board" | "backlog" | "team" | "docs" | "usage" | "settings";
  objective: number | null;
  state: CardState;
  reason: CardReason;
  until: number | null;
  decision: number | null;
  phase: Phase | "";
  small: boolean;
  department: string;
  value: "" | "high" | "medium" | "low";
  /** Its place in the queue, from 1. */
  place: number | null;
  way: Way;
  done_orders: number;
  total_orders: number;
  orders: OrderCard[];
  starlings: number;
  waits_for: number[];
  unlocks: number[];
  redone: number;
  minutes: number;
  cost_usd: number;
  paid_usd: number;
  runs: number;
  origin: "owner" | "lead" | "direction" | "team";
  request: { number: number; title: string } | null;
  branch: string;
  created_at: number;
  changed_at: number;
};
export type Objective = { id: number; title: string; icon: string; state: "active" | "met" | "dropped" };
export type OwnerBoard = {
  /** What the landscape of Today says. */
  mood: "needs" | "wrong" | "paused" | "well";
  reason: CardReason;
  until: number | null;
  starlings: number;
  questions: number;
  pulse: { running: number; needs_you: number; next: number; waiting: number; paused: number; done: number };
  objectives: Objective[];
  /** Why the queue goes in this order, once Product has put it. */
  ordered: { why: string; created_at: number } | null;
  cards: OwnerCard[];
};

/** What the team measures of its last features, lower always better. */
export type Measure = "cost" | "orders" | "passes" | "returned" | "hours" | "faults";
export type Measures = Record<Measure, number> & { features: number };
export type ImprovementChange = {
  id: number;
  title: string;
  why: string;
  kind: "rule" | "setting";
  /** Whose rule it is; empty for every department's. */
  department: string;
  setting: string;
  value: string;
  measure: Measure;
  baseline: number;
  result: number | null;
  state: "trying" | "kept" | "undone";
  /** Finished features it has been on trial for. */
  seen: number;
  created_at: number;
  judged_at: number | null;
};
export type Improvement = {
  now: Measures;
  before: Measures;
  found: string;
  last: number | null;
  next_in: number;
  changes: ImprovementChange[];
};

/** What a set of runs added up to, as the core stored it with each run. */
export type UsageTotals = {
  runs: number;
  tokens_in: number;
  tokens_out: number;
  tokens_cache: number;
  /** What it would have cost paid by use: an estimate. */
  cost_usd: number;
  /** What was really charged. */
  paid_usd: number;
  duration_ms: number;
};
export type RoleUsage = UsageTotals & { role: string };
/** A task's runs; its title is empty when the task was deleted. */
export type TaskUsage = UsageTotals & { task_id: number; title: string };
/** The runs of one department; the key is empty for the lead's and the project's calls. */
export type DepartmentUsage = UsageTotals & { department: string };
export type ModelUsage = UsageTotals & { provider: string; model: string };
/** The runs that worked for one request: the direction's own and those of its pieces and orders. */
export type RequestUsage = UsageTotals & { request_id: number; number: number; title: string };
/** A model the runs of a choice really used. */
export type UsedModel = { provider: string; model: string; runs: number; cost_usd: number };
/** What the head chose for an order (a model per seat, one effort) against what its seat runs used. */
export type ChosenTask = {
  task_id: number;
  title: string;
  effort: string;
  chosen: string[];
  used: UsedModel[];
  runs: number;
  cost_usd: number;
  /** How many of the runs were moved up to a stronger model after a failed round. */
  escalated: number;
  /** How many of the runs were moved off a restricted model. */
  rerouted: number;
};
export type ChosenDepartment = Omit<ChosenTask, "task_id" | "title" | "effort"> & {
  department: string;
  tasks: ChosenTask[];
};
/** A project's usage over a range (`from` inclusive, `to` exclusive, both optional), the costliest first. */
export type UsageSummary = {
  from: number | null;
  to: number | null;
  totals: UsageTotals;
  by_role: RoleUsage[];
  by_task: TaskUsage[];
  /** The runs of each request; the runs of no request are in `outside_request`, not here. */
  by_request: RequestUsage[];
  outside_request: UsageTotals;
  by_department: DepartmentUsage[];
  by_model: ModelUsage[];
  /** What each department's heads chose against what the runs used. */
  chosen: ChosenDepartment[];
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
  /** Who goes through it: the owner, or the team by itself. */
  audience: "owner" | "team";
  department: string;
  created_at: number;
  updated_at: number;
  /** The decision on this entry waiting for the owner (its newest round). */
  open_decision_id: number | null;
  /** The latest decision made on this entry: why it changed. */
  last_decision_id: number | null;
};

/** What choosing an option of a backlog decision does to its entry: "" leaves it proposed. */
/** What choosing an option does: to a backlog entry (planned, dropped) or to a plan at its kickoff (go, dropped). */
export type BacklogEffect = "" | "planned" | "dropped" | "go" | "extra_yes" | "extra_confirm" | "extra_no";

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
  /** Why it is asked now, and what settling it gives; empty in the older ones. */
  why: string;
  improves: string;
  /** Who worded it for the owner: Trina, or nobody (`draft`: it reads as the agent wrote it). */
  written_by: "" | "trina" | "draft";
  /** What the agent wrote before Trina worded it, as JSON; empty when there was nothing before. */
  draft: string;
  /** Why the recommended option. */
  recommendation: string;
  /** The backlog entry this decision accepts or drops. */
  backlog_id: number | null;
  /** The request it belongs to (its id), when Project direction asked it. */
  request_id: number | null;
  /** kickoff: the go-ahead on a request's plan; behalf: a choice Project direction made or proposes for the owner. */
  purpose: "" | "kickoff" | "behalf";
  /** For a behalf decision: alone, heads or specialist. */
  basis: string;
  options: DecisionOption[];
  /** The tasks blocked until this decision is made. */
  blocks: BlockedTask[];
};

export type BlockedTask = { task_id: number; title: string };

export type DecisionKind = "product" | "design" | "technical" | "process" | "cost" | "parity";

export type ProviderLimit = { provider: string; until: number; known: boolean; text: string; since: number };
/** A window of a provider: `used_pct` is what the provider says of the plan, or the estimate against a budget. */
export type Spend = { used_usd: number; budget_usd: number; used_pct: number | null; resets_at: number | null };
/** Real money this month, in all of Murmuria: the most that may be charged (0: nothing) and what was. */
export type Money = { month_cap_usd: number; month_paid_usd: number };
export type Usage = {
  money: Money;
  providers: { provider: string; limit: ProviderLimit | null; windows: { five_hour: Spend; weekly: Spend } }[];
  working: number;
  leads: number;
  /** A new version of Murmuria is ready: nothing starts, and it goes in once what works now ends. */
  updating?: boolean;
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
  /** The department it belongs to: only its own head and starlings read it. */
  department: string;
  text: string;
  source_task: number | null;
  created_at: number;
  active: boolean;
};

export type Finding = { severity: "blocking" | "major" | "minor"; text: string };

/** The request a piece came from and the fallback model it was moved to, when it was. */
export type AuditRequest = {
  number: number;
  fallback: "" | "trina" | "rumbo";
  fallback_model: string;
  fallback_reason: string;
};

export type AuditVeto = {
  verdict: "clear" | "vetoed" | "unjudged";
  broken: string[];
  reason: string;
  model: string;
};

/** One seat of an order: the model that did a part, the one it began with and how it changed. */
export type AuditSeat = {
  slot: number;
  kind: "solo" | "part" | "candidate" | "position" | "leg";
  part: string;
  model: string;
  first_model: string;
  restricted: boolean;
  rerouted_from: string;
  reroute_reason: string;
  escalated: boolean;
  state: string;
};

export type AuditRun = {
  role: string;
  member: number | null;
  model: string;
  effort: string;
  outcome: string;
  rerouted_from: string;
  escalated_from: string;
  started_at: number;
};

export type AuditOrder = {
  task_id: number;
  title: string;
  formation: string;
  unrestricted: boolean;
  state: string;
  veto: AuditVeto | null;
  seats: AuditSeat[];
  runs: AuditRun[];
};

/** Which model did each part of a piece (or of one order), with reroutes, escalations and vetoes. */
export type TaskAudit = {
  request: AuditRequest | null;
  orders: AuditOrder[];
  head_runs: AuditRun[];
};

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

export type UsageWindow = "weekly" | "five_hour";
/** `fixed` is the cap that stays when a temporary one ends. */
export type Cap = { pct: number; source: CapSource; above_global: boolean; clamped: boolean; fixed: number };
export type NewCap = { project_id: number | null; window: UsageWindow; pct: number; may_exceed_global: boolean; ends_at: number | null };

/** Something that happened to the account (`provider` and `window` empty: all of it). */
export type UsageEvent = {
  name: string;
  at: number;
  provider: string;
  window: string;
  /** `manual` when the owner said it, `detected` when Murmuria saw it. */
  source: string;
  /** What showed a detected event, in short English. */
  evidence: string;
};

export type UsageOver = { window: string; used_pct: number; cap_pct: number; resumes_at: number | null };
export type WindowUse = {
  window: string;
  budget_usd: number;
  used_usd: number;
  used_pct: number | null;
  /** When the plan's window starts again, once its provider said it. */
  resets_at: number | null;
  cap_pct: number;
  over: UsageOver | null;
  /** What this project's work would have cost paid by use, and what it was really charged. */
  project_usd: number;
  project_paid_usd: number;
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

export type Area = "coordinate" | "create" | "care" | "operate";
export const AREAS: Area[] = ["coordinate", "create", "care", "operate"];
/** How a department is on when nobody chose (see the core's departments module). */
export type Activation = "always" | "on_demand" | "per_project" | "exposed" | "scheduled";

/** A specialty: a starling of its own in its department. Songs live in the songs library. */
export type Specialty = {
  key: string;
  name: string;
  /** The house's are permanent; a head's made-to-measure ones are temporary until Silbo keeps or drops them. */
  state: "permanent" | "temporary" | "kept";
  kind: "starling" | "song";
  /** What a made-to-measure one does; empty for the house's. */
  description: string;
  /** The decision where Silbo kept or dropped it. */
  decision_id: number | null;
  /** The piece that created it. */
  task_id: number | null;
};

/** What Cifra measured of a starling call that passed more than the threshold: sizes in characters, and the biggest block (its label, what it comes from). */
export type ContextWarning = { chars: number; threshold: number; block: string; name: string; block_chars: number };

/** One agent call of a dossier: who, with what, how much it was given and what it came to. */
export type DossierRow = {
  run_id: number;
  started_at: number;
  task_id: number | null;
  task_title: string;
  /** `W-<piece>.<position>` for a work order's calls, else empty. */
  order_code: string;
  role: string;
  member: number | null;
  department: string;
  head: string;
  specialty: string;
  specialty_name: string;
  provider: string;
  model: string;
  effort: string;
  /** The order's songs by name. */
  songs: string[];
  /** The whole message the call received, in characters. */
  brief_chars: number;
  /** The part of it the head chose to pass, in characters. */
  passed_chars: number;
  tokens_read: number;
  tokens_out: number;
  cost_usd: number;
  paid_usd: number;
  duration_ms: number;
  ok: boolean;
  outcome: string;
  escalated_from: string;
  rerouted_from: string;
  /** Cifra's warning that this call was passed more context than it needs; null when it was not. */
  context_warning: ContextWarning | null;
};

/** A department with its head, its specialties and its state in a project (or one of its requests). */
export type Department = {
  key: string;
  area: Area;
  position: number;
  /** One of the project's own, not the house's. */
  custom: boolean;
  /** English; house departments are named in the owner's language by key. */
  name: string;
  head: string;
  /** The head's portrait under /guides, when it has one. */
  portrait: string | null;
  provisional: boolean;
  activation: Activation;
  specialties: Specialty[];
  active: boolean;
  /** Always on: nobody can switch it off here. */
  locked: boolean;
  source: "fixed" | "owner" | "rumbo" | "default";
  changed_at: number | null;
  /** The owner's own choice, if any. */
  owner: boolean | null;
  /** Rumbo's own choice, if any. */
  rumbo: boolean | null;
};

export type DepartmentList = { exposed: boolean; request: number; departments: Department[] };

/** A department as a board post names it: its key, its English name and its head. */
export type BoardParty = { key: string; name: string; head: string };
/** A piece a post is about, with the state it has now. */
export type BoardPiece = { id: number; title: string; state: TaskState };
/** One post of the department board: a head asks another department for something, or delivers what was asked. */
export type BoardPost = {
  id: number;
  kind: "ask" | "delivery";
  from: BoardParty;
  to: BoardParty;
  title: string;
  body: string;
  done_when: string;
  from_piece: BoardPiece | null;
  for_piece: BoardPiece | null;
  /** The ask a delivery answers. */
  reply_to: number | null;
  /** The number of the request (R-n) it belongs to. */
  request: number | null;
  created_at: number;
};

export type NewDepartment = {
  name: string;
  head: string;
  area: Area;
  specialties: { name: string }[];
};

/** A layer of the songs library: every project's (the house's), one project's, or one of its work orders'. */
export type SongLayer = "global" | "project" | "order";
/** Who wrote a song or a version: the house's seed, the owner, or Silbo (a song the owner approved). */
export type SongAuthor = "seed" | "owner" | "silbo";

/** One version in one layer's line. An inheriting version has no text: the layer takes the one above. */
export type SongVersion = {
  layer: SongLayer;
  version: number;
  body: string;
  inherit: boolean;
  author: SongAuthor;
  note: string;
  created_at: number;
};

/** One layer's line of a song, newest version first. */
export type SongLine = { layer: SongLayer; inherits: boolean; versions: SongVersion[] };

/** A song as one layer sees it, with its lines from where it starts (top first) down to that layer. */
export type Song = {
  id: number;
  /** `<department key>.<song key>`. */
  reference: string;
  name: string;
  department: string;
  /** A project's own song, not the house's: it has no layer for every project. */
  custom: boolean;
  origin: SongAuthor;
  /** The layer the text comes from. */
  layer: SongLayer;
  /** The number of that layer's version whose text is used. */
  version: number;
  body: string;
  /** Where it is vetoed for the asked layer, if it is. */
  vetoed: SongLayer | null;
  lines: SongLine[];
};

/** What a write gives back: the song as the written layer now sees it, without its lines. */
export type ResolvedSong = Omit<Song, "lines">;

export type NewSong = { department: string; name: string; body: string; note?: string };

/** The layer a song is read or written at below every project's: a project's, or with `task` one of its work orders'. */
export type SongAt = { project: number; task?: number };

export type PointKind = "must" | "should" | "constraint" | "open";

/** A request (R-n) as Trina wrote it from the owner's words, with its receipt's counts. */
export type RequestSummary = {
  id: number;
  number: number;
  /** R-n. */
  code: string;
  /** English, for the team. */
  title: string;
  owner_title: string;
  /** received before Project direction's first job; then planning, replanning, vetoed (a veto of work stops it before any plan) or its latest plan's state. */
  state: RequestState;
  /** Trina's reply that carries its receipt. */
  message_id: number | null;
  /** Numbered points (open items left out). */
  points: number;
  /** Numbered points whose every quote is in the owner's message. */
  linked: number;
  open: number;
  created_at: number;
  /** What Project direction made of it so far; null until its first plan. */
  direction: DirectionBrief | null;
};

export type RequestState = "received" | "planning" | "replanning" | "vetoed" | PlanState;
export type PlanState = "kickoff" | "filed" | "done" | "dropped" | "superseded" | "fallback";
export type RequestSize = "question" | "script" | "improvement" | "project";

/** A request's latest plan, as the request list shows it. */
export type DirectionBrief = {
  version: number;
  state: PlanState;
  size: RequestSize;
  types: string[];
  coordination: "relay" | "council";
  template: string;
  /** The convened departments (also those already finished), in relay order. */
  departments: string[];
  week_pct: number | null;
  fits: boolean;
  /** The kickoff decision while the plan waits for the owner's go-ahead. */
  kickoff_decision: number | null;
  task_count: number;
  tasks_done: number;
  owner_summary: string;
};

export type PlanMember = {
  department: string;
  position: number;
  state: "convened" | "dismissed" | "left_out" | "unavailable";
  from_template: boolean;
  why: string;
  owner_why: string;
  points: string[];
  assignment: string;
  context: string;
  dismissed_at: number | null;
  name: string;
  head: string;
  portrait: string | null;
};

export type PlannedTask = {
  position: number;
  department: string;
  title: string;
  objective: string;
  done_when: string;
  size: "small" | "normal" | "large";
  after: number[];
  task_id: number | null;
  task_state: TaskState | null;
  task_stage: string | null;
};

export type CouncilEntry = {
  round: number;
  department: string;
  agreed: boolean;
  objection: string;
  evidence: string;
  change: string;
  ruling: "" | "accepted" | "partly" | "rejected";
  reason: string;
};

export type Consult = { department: string; specialty: string; question: string; answer: string; evidence: string };

/** A choice Project direction made or proposes for the owner. */
export type BehalfChoice = {
  id: number;
  title: string;
  summary: string;
  state: Decision["state"];
  decided_by: Decision["decided_by"];
  basis: "alone" | "heads" | "specialist";
  chosen_label: string;
  recommended_label: string;
  /** The owner chose another option than Rumbo's. */
  revoked: boolean;
};

export type PlanEstimate = {
  usd: number;
  spent_usd: number;
  basis: "project" | "house" | "defaults";
  week_budget_usd: number;
  week_pct: number | null;
  used_pct: number | null;
  left_pct: number | null;
  fits: boolean;
};

/** Project direction's plan for a request: what it is, who works, how, at what cost, and what it decided. */
export type PlanView = {
  id: number;
  request_id: number;
  number: number;
  version: number;
  state: PlanState;
  size: RequestSize;
  types: string[];
  criticality: "low" | "normal" | "high";
  template: string;
  coordination: "relay" | "council";
  council_rounds: number;
  consulted: boolean;
  needs_owner: boolean;
  summary: string;
  owner_summary: string;
  estimate: PlanEstimate;
  kickoff: boolean;
  /** The kickoff decision. */
  decision_id: number | null;
  uncovered: string[];
  unsettled: string[];
  owner_note: string;
  team: PlanMember[];
  tasks: PlannedTask[];
  council: CouncilEntry[];
  consults: Consult[];
  decisions: BehalfChoice[];
  created_at: number;
  updated_at: number;
};

/** A quote of the owner's, with the words around it; `text` is exactly what they wrote, empty when not found. */
export type Source = { quote: string; found: boolean; before: string; text: string; after: string };

export type RequestPoint = {
  /** R14.1; empty for an open item. */
  code: string;
  kind: PointKind;
  text: string;
  owner_text: string;
  departments: string[];
  linked: boolean;
  sources: Source[];
};

/** A piece of the owner's message and the points (codes) that came from it. */
export type Segment = { text: string; points: string[] };

export type RequestView = RequestSummary & {
  original: string;
  language: string;
  refers_to: string;
  /** The numbered points (`points` is their count). */
  items: RequestPoint[];
  open_items: RequestPoint[];
  segments: Segment[];
  terms: { term: string; meaning: string }[];
  /** The English brief the team reads. */
  brief: string;
};

/** One of the owner's words and what it means in the project. */
export type Term = {
  id: number;
  project_id: number;
  term: string;
  meaning: string;
  learned_in: number | null;
  written_by: "trina" | "owner";
  uses: number;
  last_used_at: number | null;
  created_at: number;
  updated_at: number;
};

export type ModelCost =
  | { kind: "free" }
  | { kind: "plan" }
  | { kind: "metered"; input_usd_per_mtok: number; output_usd_per_mtok: number };

export type ModelState = "ready" | "loaded" | "downloading" | "missing" | "offered" | "not_offered" | "unknown";

/** A model of the registry, with its traits and whether it can take work now. */
export type ModelHealth = {
  provider: string;
  id: string;
  /** What a role's `<role>.model` setting holds to use it. */
  ref: string;
  label: string;
  location: "local" | "remote";
  restricted: boolean;
  /** 1 (least capable) to 5. */
  tier: number;
  cost: ModelCost;
  /** Runs through the CLI with tools; the others only take roles without tools. */
  tools: boolean;
  state: ModelState;
};

export type ProviderState =
  | "ready"
  | "missing"
  | "limited"
  | "down"
  | "too_old"
  | "not_connected"
  | "refused"
  | "unreachable";

export type ProviderHealth = {
  id: string;
  name: string;
  kind: "claude_cli" | "ollama" | "openai_compatible";
  location: "local" | "remote";
  needs_key: boolean;
  has_key: boolean;
  /** The first characters of the stored key; the key itself never reaches the panel. */
  key_hint: string | null;
  state: ProviderState;
  version: string | null;
  limit_until: number | null;
  models: ModelHealth[];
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
  createProject: (p: { name: string; description?: string; folder?: string | null; phase?: Phase }) =>
    call<Project>("POST", "/api/projects", p),
  messages: (id: number) => call<{ messages: Message[]; lead_busy: boolean }>("GET", `/api/projects/${id}/messages`),
  send: (id: number, text: string) => call<Message>("POST", `/api/projects/${id}/messages`, { text }),
  tasks: (id: number) => call<Task[]>("GET", `/api/projects/${id}/tasks`),
  /** 409 `use_retry` from done or cancelled to todo: a finished task comes back only through `retryTask`. */
  setTaskState: (id: number, state: TaskState) => call<Task>("PATCH", `/api/tasks/${id}`, { state }),
  findings: (id: number) => call<Finding[]>("GET", `/api/tasks/${id}/findings`),
  audit: (id: number) => call<TaskAudit>("GET", `/api/tasks/${id}/audit`),
  setTaskPhase: (id: number, phase: Phase | "") => call<Task>("PUT", `/api/tasks/${id}/phase`, { phase }),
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
  /** The owner's board; `all` brings back the done pieces that left it. */
  said: (id: number) => call<Said[]>("GET", `/api/tasks/${id}/said`),
  improvement: (id: number) => call<Improvement>("GET", `/api/projects/${id}/improvement`),
  improveNow: (id: number) => call<void>("POST", `/api/projects/${id}/improvement`),
  undoImprovement: (change: number) => call<void>("POST", `/api/improvements/${change}/undo`),
  cards: (id: number, all = false) => call<OwnerBoard>("GET", `/api/projects/${id}/cards${all ? "?all=true" : ""}`),
  taskSeen: (id: number) => call<void>("POST", `/api/tasks/${id}/seen`),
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
  /** The caps of every project without its own. */
  globalCaps: () => call<{ weekly: Cap; five_hour: Cap; events: UsageEvent[] }>("GET", "/api/caps"),
  addCap: (cap: NewCap) => call<{ id: number }>("POST", "/api/caps", cap),
  /** The caps per window and the latest usage events (oldest first). */
  caps: (id: number) => call<{ weekly: Cap; five_hour: Cap; events: UsageEvent[] }>("GET", `/api/projects/${id}/caps`),
  /** The house's departments, as every project starts with them. */
  houseDepartments: () => call<Department[]>("GET", "/api/departments"),
  departments: (project: number) => call<DepartmentList>("GET", `/api/projects/${project}/departments`),
  /** The owner's choice for the project; null clears it (Rumbo or the default decides). 409 `locked`. */
  setDepartment: (project: number, key: string, active: boolean | null) =>
    call<Department>("PUT", `/api/projects/${project}/departments/${encodeURIComponent(key)}`, { active }),
  /** 409 `exists` for a name the project already has; 400 `invalid` with the field. */
  addDepartment: (project: number, d: NewDepartment) =>
    call<Department>("POST", `/api/projects/${project}/departments`, d),
  /** Only the project's own; 409 `house` for the house's. */
  deleteDepartment: (project: number, key: string) =>
    call<void>("DELETE", `/api/projects/${project}/departments/${encodeURIComponent(key)}`),
  /** The project's department board, newest posts first (read only). */
  getBoard: (project: number) => call<{ posts: BoardPost[] }>("GET", `/api/projects/${project}/board`),
  /** The house's songs, each with its line for every project. */
  houseSongs: () => call<Song[]>("GET", "/api/songs"),
  /**
   * Every song the project sees (vetoed ones included, and marked), with its lines down to the project's or, with
   * `task`, down to that work order's. 422 `task_mismatch` when the task is not one of the project's work orders.
   */
  projectSongs: (project: number, task?: number) =>
    call<Song[]>("GET", `/api/projects/${project}/songs${task === undefined ? "" : `?task=${task}`}`),
  /** A house song for every project. 422 `unknown_department`; 409 `exists`; 400 `invalid` with the field. */
  addHouseSong: (s: NewSong) => call<ResolvedSong>("POST", "/api/songs", s),
  /** A song of the project's own. 422 `unknown_department`; 409 `exists`; 400 `invalid` with the field. */
  addProjectSong: (project: number, s: NewSong) => call<ResolvedSong>("POST", `/api/projects/${project}/songs`, s),
  /** A new version of the text: for a project or one of its work orders, or for every project when `at` is null. */
  songVersion: (song: number, at: SongAt | null, body: string, note = "") =>
    call<ResolvedSong>("POST", `/api/songs/${song}/versions`, { project: at?.project ?? null, task: at?.task, body, note }),
  /** The layer takes the text above again. 409 `nothing_above` or `already_inherits`. */
  inheritSong: (song: number, at: SongAt, note = "") =>
    call<ResolvedSong>("POST", `/api/songs/${song}/inherit`, { project: at.project, task: at.task, note }),
  /** Veto the song for a project or one of its work orders, or lift the veto. */
  vetoSong: (song: number, at: SongAt, vetoed: boolean) =>
    call<ResolvedSong>("PUT", `/api/songs/${song}/veto`, { project: at.project, task: at.task, vetoed }),
  requests: (project: number) => call<RequestSummary[]>("GET", `/api/projects/${project}/requests`),
  request: (project: number, n: number) => call<RequestView>("GET", `/api/projects/${project}/requests/${n}`),
  /** Every agent call of a piece (its own and its orders'), oldest first. */
  taskDossier: (project: number, task: number) => call<DossierRow[]>("GET", `/api/projects/${project}/tasks/${task}/dossier`),
  /** Every agent call of R-n: Project direction's and its pieces'. */
  requestDossier: (project: number, n: number) => call<DossierRow[]>("GET", `/api/projects/${project}/requests/${n}/dossier`),
  /** Project direction's latest plan of R-n (null while the first is being made). 404 for no such request. */
  plan: (project: number, n: number) =>
    call<{ state: RequestState; plan: PlanView | null }>("GET", `/api/projects/${project}/requests/${n}/plan`),
  glossary: (project: number) => call<Term[]>("GET", `/api/projects/${project}/glossary`),
  /** 409 `exists` for a word already there; 422 `invalid` with the field. */
  addTerm: (project: number, t: { term: string; meaning: string }) =>
    call<Term>("POST", `/api/projects/${project}/glossary`, t),
  patchTerm: (id: number, p: { term?: string; meaning?: string }) => call<Term>("PATCH", `/api/glossary/${id}`, p),
  deleteTerm: (id: number) => call<void>("DELETE", `/api/glossary/${id}`),
  /** Every provider and model with its health; `refresh` asks each provider again instead of a kept answer. */
  providers: (refresh = false) =>
    call<ProviderHealth[]>("GET", refresh ? "/api/providers?refresh=true" : "/api/providers"),
  /** Keep a provider's key in the data folder. 400 `invalid` for an empty key or a provider that takes none. */
  putProviderKey: (id: string, key: string) => call<void>("PUT", `/api/providers/${id}/key`, { key }),
  deleteProviderKey: (id: string) => call<void>("DELETE", `/api/providers/${id}/key`),
};
