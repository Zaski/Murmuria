import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { api } from "./api";
import { fmt, t, usd } from "./i18n";
import { Icon } from "./icons";

export const MONEY_CAP = "money.month_cap_usd";

/**
 * Real money: what was charged this month, against the most that may be. Off until the owner sets a limit, and setting
 * or raising one asks twice; lowering it or switching it off never does.
 */
export function RealMoney() {
  const client = useQueryClient();
  const usage = useQuery({ queryKey: ["usage-now"], queryFn: api.usageNow, refetchInterval: 30_000 });
  const put = useMutation({
    mutationFn: (cap: number) => api.putSetting(MONEY_CAP, cap),
    onSuccess: () => close(),
    onSettled: () => {
      void client.invalidateQueries({ queryKey: ["usage-now"] });
      void client.invalidateQueries({ queryKey: ["settings"] });
    },
  });
  const [draft, setDraft] = useState<string | null>(null);
  const [asking, setAsking] = useState<number | null>(null);
  const close = () => {
    setDraft(null);
    setAsking(null);
  };
  const money = usage.data?.money;
  if (!money) return null;
  const { month_cap_usd: cap, month_paid_usd: paid } = money;
  const on = cap > 0;
  const amount = Number((draft ?? "").replace(",", "."));
  const valid = Number.isFinite(amount) && amount > 0;
  const next = () => {
    if (!valid) return;
    if (amount > cap) setAsking(amount);
    else put.mutate(amount);
  };
  return (
    <section className="card real-money" id="money">
      <div className="real-money-head">
        <h3>{t("money.title")}</h3>
        <span className={`chip ${on ? "warn" : "ok"}`}>{t(on ? "money.on" : "money.off")}</span>
      </div>
      <p className="real-money-now">
        <strong>{usd(paid)}</strong> <span className="muted">{on ? fmt("money.ofCap", { cap: usd(cap) }) : t("money.thisMonth")}</span>
      </p>
      {on && (
        <span className="bar wide" aria-hidden="true">
          <span className={paid >= cap ? "bad" : paid >= cap * 0.8 ? "warn" : ""} style={{ width: `${Math.min(100, (paid / cap) * 100)}%` }} />
        </span>
      )}
      <p className="hint">{t(on ? "money.on.hint" : "money.off.hint")}</p>
      {asking !== null ? (
        <div className="real-money-ask" role="alertdialog" aria-label={t("money.confirm.title")}>
          <p>
            <Icon name="alert" size={16} /> <b>{fmt("money.confirm", { cap: usd(asking) })}</b>
          </p>
          <div className="row">
            <button className="small" autoFocus onClick={close}>
              {t("money.cancel")}
            </button>
            <button className="small danger" disabled={put.isPending} onClick={() => put.mutate(asking)}>
              {fmt("money.confirm.yes", { cap: usd(asking) })}
            </button>
          </div>
        </div>
      ) : draft !== null ? (
        <form
          className="row"
          onSubmit={(e) => {
            e.preventDefault();
            next();
          }}
        >
          <label className="row">
            {t("money.limit")}
            <input type="number" min="0" step="any" inputMode="decimal" autoFocus value={draft} onChange={(e) => setDraft(e.target.value)} />
          </label>
          <button className="small primary" type="submit" disabled={!valid || put.isPending}>
            {t("money.next")}
          </button>
          <button className="small" type="button" onClick={close}>
            {t("money.cancel")}
          </button>
        </form>
      ) : (
        <div className="row">
          <button className="small" onClick={() => setDraft(on ? String(cap) : "")}>
            {t(on ? "money.change" : "money.allow")}
          </button>
          {on && (
            <button className="small" disabled={put.isPending} onClick={() => put.mutate(0)}>
              {t("money.stop")}
            </button>
          )}
        </div>
      )}
      {put.isError && <p className="field-error">{t("money.failed")}</p>}
    </section>
  );
}
