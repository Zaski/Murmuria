// What the owner's board says of a card in words. The core works out every state; here each one only gets its sentence.

import { useQuery } from "@tanstack/react-query";
import { api, type CardState, type Department, type OrderCard, type OwnerBoard, type OwnerCard } from "./api";
import { ago, at, count, fmt, t, tx } from "./i18n";
import { specialtyName, stageRole } from "./people";

export function useBoard(project: number, all = false) {
  return useQuery({ queryKey: ["cards", project, all], queryFn: () => api.cards(project, all) });
}

/** The order someone has in their hands now. */
export const orderNow = (c: OwnerCard): OrderCard | undefined => c.orders.find((o) => o.state === "running");

const headOf = (c: { department: string }, ds?: Department[]) => ds?.find((d) => d.key === c.department)?.head ?? t("who.head");

export function specialty(o: OrderCard, c: OwnerCard, ds?: Department[]): string {
  const d = ds?.find((x) => x.key === c.department);
  const s = d?.specialties.find((x) => x.key === o.specialty);
  return d && s ? specialtyName(d, s) : o.specialty;
}

/** Who has the card now and what they do with it, in one line. */
export function nowLine(c: OwnerCard, board: OwnerBoard, ds?: Department[]): string {
  const title = (id: number) => board.cards.find((x) => x.id === id)?.title ?? `#${id}`;
  switch (c.state) {
    case "running": {
      const o = orderNow(c);
      if (!o) return c.total_orders > 0 ? t("now.joining") : fmt("now.sharing", { head: headOf(c, ds) });
      const role = stageRole(o.stage);
      const who = role === "head_review" ? headOf(c, ds) : specialty(o, c, ds);
      const key = role === "head_review" || role === "visto" || role === "lookout" || role === "integrator" ? role : "starling";
      return fmt(`now.${key}`, { who, title: o.title });
    }
    case "needs_you":
      return tx(`reason.${c.reason}`);
    case "next":
      return c.place === 1 ? t("now.first") : fmt("now.place", { n: c.place ?? 0 });
    case "waiting":
      return c.waits_for.length > 1
        ? fmt("now.waitsMore", { title: title(c.waits_for[0]!), n: c.waits_for.length - 1 })
        : fmt("now.waits", { title: title(c.waits_for[0] ?? 0) });
    case "paused":
      return c.until ? `${tx(`reason.${c.reason}`)} ${fmt("now.until", { when: at(c.until) })}` : tx(`reason.${c.reason}`);
    case "done":
      return fmt("now.done", { when: ago(c.changed_at) });
    case "dropped":
      return fmt("now.dropped", { when: ago(c.changed_at) });
  }
}

/** The state of an order said where a person reads it. */
export function orderState(o: OrderCard, c: OwnerCard, ds?: Department[]): string {
  if (o.state === "next") return t("order.after");
  if (o.state !== "running") return tx(`card.state.${o.state}`);
  const role = stageRole(o.stage);
  if (role === "head_review") return fmt("order.now.head_review", { who: headOf(c, ds) });
  return tx(`order.now.${role === "visto" || role === "lookout" || role === "integrator" ? role : "starling"}`);
}

/** The states in the order the board tells them. */
export const STATES = ["running", "needs_you", "next", "waiting", "paused", "done", "dropped"] as const satisfies CardState[];
export const inState = (b: OwnerBoard, s: CardState) => b.cards.filter((c) => c.state === s);
export const passes = (n: number) => (n > 1 ? count("card.times", n) : "✓");
