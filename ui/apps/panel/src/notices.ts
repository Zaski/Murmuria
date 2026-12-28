import type { Message } from "./api";
import { capText, parseCap, usageWindow } from "./caps";
import { at, fmt, t, tx, usd, whenShort } from "./i18n";
import { roleName } from "./people";
import { leadModelWaitText, refName } from "./registry";

/**
 * The chat's notices, as the core stores them (`<kind>|<field>|…`), turned into one short line in the owner's
 * language, the place its button leads to and the detail its tooltip holds.
 */

/** Where a notice's button leads, if it has one. */
export type NoticeTarget =
  | { to: "task"; id: number }
  | { to: "decision"; id: number }
  | { to: "doc"; id: number; label: string }
  | { to: "tab"; tab: "board" | "usage" | "decisions" | "settings"; label: string }
  | { to: "plan"; number: number; label: string; primary: boolean }
  | null;

const split = (body: string) => {
  const [code, ...rest] = body.split("|");
  return { code, rest };
};

const positive = (s: string | undefined) => {
  const n = Number(s);
  return Number.isInteger(n) && n > 0 ? n : null;
};

/** Why Vigía stopped a request: a veto it breaks, or, for anything else, that it could not be judged. */
const vetoCause = (s: string | undefined) => (s === "veto" ? "veto" : "unjudged");

/** A request as people know it, `R-3`; an unreadable number gives nothing to name it by. */
const requestCode = (s: string | undefined) => {
  const n = positive(s);
  return n ? `R-${n}` : t("notice.thisRequest");
};

const until = (s: string | undefined) => (/^\d+$/.test(s ?? "") && Number(s) > 0 ? Number(s) : null);

/** A reset this close to now needs no time in its notice ("a las 14:02" for something a minute old adds nothing). */
const JUST_NOW_MS = 10 * 60_000;

/** A notice as one line of Trina's. Free text after a limit's time (the provider's own words) is never shown. */
export function noticeText(m: Pick<Message, "body">): string {
  const { code, rest } = split(m.body);
  switch (code) {
    case "lead_model_wait":
      return leadModelWaitText(m.body);
    case "task_done": {
      const [, title, branch] = rest;
      return fmt(branch ? "notice.task_done" : "notice.task_done_here", { title: title ?? "" });
    }
    // `task_integrated|<task>|<title>|<short commit>|<1 when published>` and `integration_failed|<task>|<kind>|<title>`.
    case "task_integrated": {
      const [, title, , pushed] = rest;
      return fmt(pushed === "1" ? "notice.task_integrated_pushed" : "notice.task_integrated", { title: title ?? "" });
    }
    // `told|<task>|<title>|<what the owner has now>`, in the words of Communication's writer.
    case "told": {
      const [, title, ...said] = rest;
      return fmt("notice.told", { title: title ?? "", said: said.join("|") });
    }
    case "integration_failed": {
      const [, kind, ...title] = rest;
      const known = ["conflict", "checks", "vigia"].includes(kind ?? "");
      return fmt(known ? `notice.integration_failed.${kind}` : "notice.integration_failed", { title: title.join("/") });
    }
    case "task_waiting":
    case "task_blocked":
      return fmt(`notice.${code}`, { title: rest[1] ?? "" });
    case "question": {
      const [, , role, ...title] = rest;
      return fmt("notice.question", { who: roleName(role ?? ""), title: title.join("|") });
    }
    case "shared_left": {
      const [, , folder, ...title] = rest;
      const name = title.join("|");
      return fmt(name ? "notice.shared_left" : "notice.shared_left_plain", { folder: folder ?? "", title: name });
    }
    case "report": {
      const [, author, ...title] = rest;
      return fmt("notice.report", { who: roleName(author ?? ""), title: title.join("|") });
    }
    case "answered": {
      const [, , label, ...title] = rest;
      const name = title.join("|");
      const key = (label ? "notice.answered" : "notice.answeredNotes") + (name ? "" : "Plain");
      return fmt(key, { label: label ?? "", title: name });
    }
    case "limit": {
      const ms = until(rest[0]);
      return ms ? fmt("notice.limit", { when: at(ms) }) : t("notice.limit_plain");
    }
    case "lead_limit": {
      const ms = until(rest[0]);
      return ms ? fmt("notice.lead_limit_at", { when: at(ms) }) : t("notice.lead_limit");
    }
    // `usage_reset|<reset_used|usage_promotion>|<window>|<at>|<tasks released>`.
    case "usage_reset": {
      const [kind, window, time, released] = rest;
      const event = kind === "usage_promotion" ? "usage_promotion" : "usage_reset";
      const ms = until(time);
      // The time only goes in when it tells the owner something: not for a reset that just happened.
      const when = ms && Math.abs(Date.now() - ms) > JUST_NOW_MS ? whenShort(ms) : "";
      const n = Number(released);
      const line = fmt(`notice.${event}.${usageWindow(window ?? "") ?? "other"}`, { when });
      return n >= 1 ? `${line} ${fmt(`notice.usage_released.${n === 1 ? "one" : "many"}`, { n })}` : line;
    }
    // `update_failed|<build|trial|start>|<commit>`: a new version of Murmuria that did not make it.
    case "update_failed":
      return tx(`notice.update_failed.${rest[0] === "start" ? "start" : "build"}`);
    case "task_cap":
    case "lead_cap": {
      const hold = parseCap(m.body);
      if (!hold) return tx(`notice.${code}`);
      const vars = { window: tx(`caps.window.${hold.window}`), cap: hold.cap, when: hold.resumesAt ? at(hold.resumesAt) : "" };
      return fmt(`notice.${code}.${hold.resumesAt ? "until" : "raise"}`, vars);
    }
    case "lead_failed": {
      const reason = rest.join("|").trim();
      return reason === "session" || reason === "database" ? tx(`notice.lead_failed.${reason}`) : t("notice.lead_failed");
    }
    // Project direction's: `kickoff|n|decision|title`, `budget_warn|n|decision|pct|title`, `replanned|n|version|title`,
    // `direction_failed|n|title`, `budget_over|n|title`, `vetoed|n|<veto|unjudged>|title` (a request with no plan),
    // `replan_vetoed|n|<veto|unjudged>|title` (its plan goes on) and `fallback|n|<who>|<model>|title`.
    case "kickoff":
    case "replanned":
      return fmt(`notice.${code}`, { title: rest.slice(2).join("|") });
    // `improved|<on trial>|<kept>|<undone>|<what stood out>`.
    case "improved": {
      const [tried, kept, undone, ...found] = rest;
      const parts = [
        ["tried", tried],
        ["kept", kept],
        ["undone", undone],
      ]
        .filter(([, n]) => Number(n) > 0)
        .map(([k, n]) => fmt(n === "1" ? `notice.improved.${k}One` : `notice.improved.${k}`, { n: n ?? "" }));
      return [found.join("|"), ...parts].filter(Boolean).join(" ");
    }
    case "budget_warn":
      return fmt("notice.budget_warn", { pct: rest[2] ?? "", title: rest.slice(3).join("|") });
    case "direction_failed":
    case "budget_over":
      return fmt(`notice.${code}`, { title: rest.slice(1).join("|") });
    case "vetoed":
    case "replan_vetoed":
      return fmt(`notice.${code}.${vetoCause(rest[1])}`, { code: requestCode(rest[0]), title: rest.slice(2).join("|") });
    case "fallback":
      return fmt(`notice.fallback.${rest[1] === "trina" ? "trina" : "rumbo"}`, {
        code: requestCode(rest[0]),
        title: rest.slice(3).join("|"),
      });
    // `outage_move|<task>|<local|provider>|<from>|<to>`: a task went on with another model because Claude ran out of
    // usage; `extra_ask|<decision>|<cap>`: Murmuria asks to buy extra usage; `extra_spent|<grant>|<spent>|<cap>`: the cap of
    // an extra usage grant was reached. Amounts are dollars.
    case "outage_move": {
      const [, way, , to] = rest;
      const name = to ? refName(to) : "";
      const kind = name && (way === "local" || way === "provider") ? way : "other";
      return fmt(`notice.outage_move.${kind}`, { to: name });
    }
    // `context_big|<piece>`: Cifra saw an order of the piece that was passed far more context than it needs.
    case "context_big":
      return t("notice.context_big");
    case "extra_ask": {
      const cap = Number(rest[1]);
      return Number.isFinite(cap) && cap > 0 ? fmt("notice.extra_ask", { cap: usd(cap) }) : t("notice.extra_ask_plain");
    }
    case "extra_spent": {
      const spent = Number(rest[1]);
      const cap = Number(rest[2]);
      const known = rest[1] && rest[2] && Number.isFinite(spent) && Number.isFinite(cap) && spent >= 0 && cap > 0;
      return known ? fmt("notice.extra_spent", { spent: usd(spent), cap: usd(cap) }) : t("notice.extra_spent_plain");
    }
    // `song_kept|<decision>|<own|clash|used|elsewhere>|<song name>`: a song that did not go where the owner chose.
    case "song_kept": {
      const [, why, ...name] = rest;
      const known = ["own", "clash", "used", "elsewhere"].includes(why ?? "");
      return fmt(known ? `notice.song_kept.${why}` : "notice.song_kept", { title: name.join("|") });
    }
  }
  const key = `notice.${code}`;
  return tx(key) === key ? t("msg.info") : tx(key);
}

/** A notice of a wait that has ended already: what it says is no longer so. */
export function isOver(m: Pick<Message, "body">): boolean {
  const { code, rest } = split(m.body);
  const caps = code === "task_cap" || code === "lead_cap";
  const ends = caps ? parseCap(m.body)?.resumesAt : code === "limit" || code === "lead_limit" ? until(rest[0]) : null;
  return !!ends && ends <= Date.now();
}

/** What a failed answer's technical detail is, when it says more than one of the reasons the line already names. */
export function noticeTechnical(m: Pick<Message, "body">): string {
  const { code, rest } = split(m.body);
  if (code !== "lead_failed") return "";
  const reason = rest.join("|").trim();
  return reason === "session" || reason === "database" ? "" : reason;
}

/** The decision a task's question became: `task_waiting|<task>|<title>|<decision>`; null in older notices. */
export function waitingDecision(body: string): number | null {
  return positive(body.split("|")[3]);
}

/**
 * Where a notice's button leads: the task card, the decision, the doc, or a tab. Trina's notices about her own
 * reply (`lead_*` other than a cap) have none: the action is writing again, in the composer right below. That is
 * also the action for a request Vigía could not judge and that has no plan to show.
 */
export function noticeTarget(m: Pick<Message, "body">): NoticeTarget {
  const { code, rest } = split(m.body);
  const decisions = { to: "tab", tab: "decisions", label: t("msg.toDecisions") } as const;
  const task = (s: string | undefined): NoticeTarget => {
    const id = positive(s);
    return id ? { to: "task", id } : null;
  };
  const decision = (id: number | null): NoticeTarget => (id ? { to: "decision", id } : decisions);
  const doc = (s: string | undefined, label: string): NoticeTarget => {
    const id = positive(s);
    return id ? { to: "doc", id, label } : null;
  };
  switch (code) {
    case "task_done":
    case "told":
    case "task_integrated":
    case "integration_failed":
    case "task_blocked":
    case "answered":
    case "outage_move":
    case "context_big":
      return task(rest[0]);
    case "question":
      return decision(positive(rest[1]));
    case "decision":
    case "song_kept":
    case "extra_ask":
      return decision(positive(rest[0]));
    case "task_waiting":
      return decision(waitingDecision(m.body));
    case "report":
      return doc(rest[0], t("notice.readReport"));
    case "shared_left":
      return doc(rest[1], t("notice.seeChanges"));
    case "limit":
    case "usage_reset":
      return { to: "tab", tab: "board", label: t("notice.toBoard") };
    case "task_cap":
    case "lead_cap":
    case "extra_spent":
      return { to: "tab", tab: "usage", label: t("notice.toUsage") };
    case "kickoff":
    case "vetoed":
    case "budget_warn":
    case "replanned":
    case "direction_failed":
    case "replan_vetoed":
    case "fallback":
    case "budget_over": {
      const number = positive(rest[0]);
      const primary = code === "kickoff" || code === "budget_warn";
      return number ? { to: "plan", number, label: primary ? t("notice.decideKickoff") : t("notice.seePlan"), primary } : null;
    }
  }
  return null;
}

/** The detail a notice keeps for its tooltip: a finished task's branch or commit, or how far a cap's usage went. */
export function noticeHint(m: Pick<Message, "body">): string {
  const { code, rest } = split(m.body);
  if (code === "task_done" || code === "task_integrated") return rest[2] ?? "";
  if (code === "task_cap" || code === "lead_cap") {
    const hold = parseCap(m.body);
    return hold ? capText(hold) : "";
  }
  return "";
}
