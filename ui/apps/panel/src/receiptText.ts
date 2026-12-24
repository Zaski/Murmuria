// The fidelity receipt of a request: how many of its points the core found in the owner's own words. The counts and
// every offset come from the core; the panel only words them.

import type { PointKind, RequestSummary } from "./api";
import { count, fmt, tx } from "./i18n";

/** ok when every numbered point is linked to the owner's words, warn when one is not. */
export function receiptTone(r: Pick<RequestSummary, "points" | "linked">): "ok" | "warn" {
  return r.linked >= r.points ? "ok" : "warn";
}

/** «5 de 5 puntos». */
export function receiptCount(r: Pick<RequestSummary, "points" | "linked">): string {
  return count("receipt.points", r.points, { linked: r.linked });
}

/** «Encargo R-14». */
export function requestName(r: Pick<RequestSummary, "code">): string {
  return fmt("receipt.code", { code: r.code });
}

/** A quiet word for what a point is; none for what was simply asked for. */
export function kindLabel(kind: PointKind): string | null {
  return kind === "must" ? null : tx(`receipt.kind.${kind}`);
}

/** The request of a reply of Trina's, if it carried one. */
export function requestOf<T extends Pick<RequestSummary, "message_id">>(all: T[] | undefined, message: number): T | undefined {
  return all?.find((r) => r.message_id === message);
}
