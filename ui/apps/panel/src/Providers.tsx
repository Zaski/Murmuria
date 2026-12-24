import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { api, type ModelHealth, type ProviderHealth } from "./api";
import { at, fmt, t, tx, usd } from "./i18n";
import { Icon } from "./icons";
import { costText, stateTone, traits } from "./registry";

/** The registry with its health, polled while the card is on screen. */
export function useProviders() {
  return useQuery({ queryKey: ["providers"], queryFn: () => api.providers(), refetchInterval: 15_000 });
}

/** Where Murmuria's starlings can run: each provider with its state, and its models behind a whole-row toggle. */
export function Providers() {
  const q = useProviders();
  const client = useQueryClient();
  const [open, setOpen] = useState<string | null>(null);
  const check = useMutation({
    mutationFn: () => api.providers(true),
    onSuccess: (list) => client.setQueryData(["providers"], list),
  });
  return (
    <section className="card prov-card">
      <h3>
        <Icon name="layers" size={18} /> {t("prov.title")}
      </h3>
      <p className="hint">{t("prov.hint")}</p>
      {q.isError && <p className="field-error">{t("prov.loadError")}</p>}
      <ul className="prov-list">
        {(q.data ?? []).map((p) => (
          <ProviderRow key={p.id} p={p} open={open === p.id} toggle={() => setOpen(open === p.id ? null : p.id)} />
        ))}
      </ul>
      <div className="actions">
        <button className="small" disabled={check.isPending} onClick={() => check.mutate()}>
          <Icon name="retry" size={15} /> {check.isPending ? t("prov.checking") : t("prov.checkNow")}
        </button>
      </div>
    </section>
  );
}

function ProviderRow({ p, open, toggle }: { p: ProviderHealth; open: boolean; toggle: () => void }) {
  const state =
    p.state === "limited" && p.limit_until ? fmt("prov.state.limitedUntil", { when: at(p.limit_until) }) : tx(`prov.state.${p.state}`);
  return (
    <li className="prov-item">
      <button className="prov-row" aria-expanded={open} onClick={toggle}>
        <Icon name={open ? "down" : "right"} size={16} />
        <span className="prov-name">
          <strong>{p.name}</strong>
          <span className="faint">{tx(`prov.kind.${p.kind}`)}</span>
        </span>
        <span className={`chip ${stateTone(p.state)}`}>{state}</span>
      </button>
      {open && (
        <div className="prov-detail">
          {p.state !== "ready" && <p className="hint">{tx(`prov.stateHint.${p.state}`)}</p>}
          {p.version && <p className="hint">{fmt("prov.version", { version: p.version })}</p>}
          <ul className="prov-models">
            {p.models.map((m) => (
              <ModelRow key={m.ref} m={m} />
            ))}
          </ul>
          {p.needs_key && <KeyForm p={p} />}
        </div>
      )}
    </li>
  );
}

function ModelRow({ m }: { m: ModelHealth }) {
  return (
    <li className="prov-model">
      <span className="prov-model-name">
        <strong>{m.label}</strong>
        <code className="faint">{m.id}</code>
      </span>
      <span className="prov-traits">
        {traits(m).map((w) => (
          <span key={w} className="chip">
            {w}
          </span>
        ))}
        <span className="chip">{costText(m.cost, usd)}</span>
      </span>
      {m.state !== "unknown" && <span className={`chip prov-model-state ${stateTone(m.state)}`}>{tx(`prov.model.${m.state}`)}</span>}
    </li>
  );
}

/** A provider's key: typed once, kept in Murmuria's data folder, never shown again (only its first characters). */
function KeyForm({ p }: { p: ProviderHealth }) {
  const [draft, setDraft] = useState("");
  const client = useQueryClient();
  const done = () => client.invalidateQueries({ queryKey: ["providers"] });
  const save = useMutation({
    mutationFn: () => api.putProviderKey(p.id, draft),
    onSuccess: () => setDraft(""),
    onSettled: done,
  });
  const remove = useMutation({ mutationFn: () => api.deleteProviderKey(p.id), onSettled: done });
  return (
    <form
      className="prov-key"
      onSubmit={(e) => {
        e.preventDefault();
        if (draft.trim()) save.mutate();
      }}
    >
      <label className="hint" htmlFor={`key-${p.id}`}>
        {p.has_key && p.key_hint ? fmt("prov.key.saved", { hint: p.key_hint }) : t("prov.key.none")}
      </label>
      <div className="row">
        <input
          id={`key-${p.id}`}
          type="password"
          autoComplete="off"
          spellCheck={false}
          value={draft}
          placeholder={t("prov.key.placeholder")}
          onChange={(e) => setDraft(e.target.value)}
        />
        <button className="small" disabled={!draft.trim() || save.isPending}>
          {t("prov.key.save")}
        </button>
        {p.has_key && (
          <button type="button" className="ghost small" disabled={remove.isPending} onClick={() => remove.mutate()}>
            {t("prov.key.remove")}
          </button>
        )}
      </div>
      {(save.isError || remove.isError) && <p className="field-error">{t("prov.key.error")}</p>}
      <p className="hint">{t("prov.key.where")}</p>
    </form>
  );
}
