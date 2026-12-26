import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { type ReactNode, useState } from "react";
import { api, type AuditOrder, type AuditSeat, type AuditVeto, type Task } from "./api";
import { fmt, t, tx } from "./i18n";
import { Icon } from "./icons";
import { modelName } from "./registry";

/** The part a seat did: its own name, or the order's title when the order is one piece of work. */
function partName(seat: AuditSeat, order: AuditOrder): string {
  return seat.kind === "solo" || !seat.part.trim() ? order.title : seat.part;
}

/** What a seat says about its model: who did it, or, when a model refused, who refused and who did it. */
function seatText(seat: AuditSeat): string {
  if (seat.rerouted_from) return fmt("audit.rerouted", { from: modelName(seat.rerouted_from), to: modelName(seat.model) });
  const who = modelName(seat.model);
  return seat.escalated && seat.first_model ? `${who}, ${fmt("audit.escalated", { from: modelName(seat.first_model) })}` : who;
}

/**
 * A line that keeps its reason behind itself: the whole line is the button, and the reason opens under it. Nothing
 * around it moves except what comes after, so the page stays where the owner left it.
 */
function Line({ reason, label, children }: { reason: string; label: string; children: ReactNode }) {
  const [shown, setShown] = useState(false);
  if (!reason.trim()) return <div className="audit-line">{children}</div>;
  return (
    <>
      <button type="button" className="audit-line audit-toggle" aria-expanded={shown} onClick={() => setShown((v) => !v)}>
        {children}
        <Icon name="info" size={15} />
        <span className="vh">{label}</span>
      </button>
      {shown && <p className="audit-reason pre">{reason}</p>}
    </>
  );
}

function Seat({ seat, order }: { seat: AuditSeat; order: AuditOrder }) {
  const part = partName(seat, order);
  return (
    <li>
      <Line reason={seat.reroute_reason} label={fmt("audit.whyOf", { part })}>
        <span className="audit-part">{part}</span>
        <span className="audit-model">{seatText(seat)}</span>
        <span className={`chip ${seat.restricted ? "ok" : "warn"}`}>{t(seat.restricted ? "audit.restricted" : "audit.unrestricted")}</span>
      </Line>
    </li>
  );
}

function VetoLine({ veto }: { veto: AuditVeto }) {
  const broken = veto.broken.filter((b) => b.trim()).join(", ");
  return (
    <Line reason={veto.reason} label={t("audit.vetoWhy")}>
      <span className="audit-part">{broken ? fmt("audit.vetoed", { veto: broken }) : t("audit.vetoedPlain")}</span>
    </Line>
  );
}

function Order({ order, titled }: { order: AuditOrder; titled: boolean }) {
  const vetoed = order.veto?.verdict === "vetoed";
  return (
    <li className="audit-order">
      {titled && <p className="audit-title">{order.title}</p>}
      <ul className="audit-seats">
        {vetoed && order.veto && (
          <li>
            <VetoLine veto={order.veto} />
          </li>
        )}
        {order.seats.map((seat) => (
          <Seat key={`${seat.kind}-${seat.slot}`} seat={seat} order={order} />
        ))}
      </ul>
    </li>
  );
}

/**
 * Who did each part of a task, loaded only while the fold is open; opening it moves nothing and reorders nothing. A
 * closed fold asks for nothing, and reopened it shows the last answer until the newer one comes.
 */
export function AuditFold({ task }: { task: Task }) {
  const [open, setOpen] = useState(false);
  // Kept while a newer answer loads, so a working task's refresh never empties the open fold.
  const audit = useQuery({
    queryKey: ["audit", task.id, task.updated_at],
    queryFn: () => api.audit(task.id),
    enabled: open,
    placeholderData: keepPreviousData,
  });
  const data = audit.data;
  const fallback = data?.request?.fallback;
  const titled = (data?.orders.length ?? 0) > 1 || (data?.orders ?? []).some((o) => o.seats.length > 1);
  const empty = data && !fallback && data.orders.every((o) => o.seats.length === 0 && o.veto?.verdict !== "vetoed");
  return (
    <details className="more audit" onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary>
        <Icon name="info" size={15} /> {t("audit.fold")}
      </summary>
      <div className="more-body">
        {audit.isError && !data ? (
          <p role="alert">{t("audit.failed")}</p>
        ) : !data ? (
          <p aria-live="polite">{t("audit.loading")}</p>
        ) : (
          <>
            {(fallback === "trina" || fallback === "rumbo") && data.request && (
              <div className="audit-fallback">
                <Line reason={data.request.fallback_reason} label={t("audit.fallbackWhy")}>
                  <span className="audit-part">{tx(`audit.fallback.${fallback}`)}</span>
                </Line>
              </div>
            )}
            {empty ? (
              <p>{t("audit.none")}</p>
            ) : (
              <ul className="audit-orders">
                {data.orders.map((o) => (
                  <Order key={o.task_id} order={o} titled={titled} />
                ))}
              </ul>
            )}
          </>
        )}
      </div>
    </details>
  );
}
