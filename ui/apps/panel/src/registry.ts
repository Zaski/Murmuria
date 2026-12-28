// The provider and model registry as the panel shows it: the model choices for a role, and the words for each
// trait and state. Pure, so it can be tested without a page.

import type { ModelCost, ModelHealth, ProviderHealth } from "./api";
import { fmt, tx } from "./i18n";

/** A model as people say it: "claude-sonnet-5-5" is "Sonnet 5.5", "opus" is "Opus"; anything else as it came. */
export function modelName(model: string): string {
  const m = /^(?:claude-)?([a-z]+)((?:-\d+)*)$/.exec(model.trim());
  if (!m) return model;
  const family = m[1].charAt(0).toUpperCase() + m[1].slice(1);
  const version = m[2].split("-").filter(Boolean).join(".");
  return version ? `${family} ${version}` : family;
}

/** The roles that work from their prompt alone, so a provider without tools may take them. */
export const TEXT_ROLES = ["coach", "writer", "improver"];

/** Claude's models, for a select drawn before the registry has loaded. */
const CLAUDE = ["fable", "opus", "sonnet", "haiku"];

export type ModelOption = { value: string; label: string };
export type ModelGroup = { label: string; options: ModelOption[] };

/** A model is ready for work now. */
export function ready(m: Pick<ModelHealth, "state">): boolean {
  return m.state === "ready" || m.state === "loaded" || m.state === "offered";
}

function claudeLabel(id: string): string {
  return CLAUDE.includes(id) ? tx(`model.${id}`) : id;
}

/**
 * The choices of a role's model select, grouped by where they run: Claude; the local models, each with its state
 * when it is not ready yet; the models of a connected provider without tools only for the roles that need none. The
 * stored value is always among them, so a select never shows something it does not hold.
 */
export function modelOptions(list: ProviderHealth[], roleKey: string, current: string): ModelGroup[] {
  const groups: ModelGroup[] = [];
  const claude = list.find((p) => p.kind === "claude_cli");
  groups.push({
    label: claude?.name ?? "Claude",
    options: (claude ? claude.models.map((m) => m.id) : CLAUDE).map((id) => ({ value: id, label: claudeLabel(id) })),
  });
  for (const p of list.filter((p) => p.kind === "ollama")) {
    groups.push({
      label: fmt("prov.group.local", { name: p.name }),
      options: p.models.map((m) => ({
        value: m.ref,
        label: ready(m) || m.state === "unknown" ? m.label : `${m.label} (${tx(`prov.model.${m.state}`)})`,
      })),
    });
  }
  if (TEXT_ROLES.includes(roleKey)) {
    for (const p of list.filter((p) => p.kind === "openai_compatible" && p.state === "ready")) {
      const offered = p.models.filter((m) => m.state !== "not_offered");
      if (offered.length) groups.push({ label: p.name, options: offered.map((m) => ({ value: m.ref, label: m.label })) });
    }
  }
  const all = groups.flatMap((g) => g.options.map((o) => o.value));
  if (current && !all.includes(current)) groups.push({ label: tx("prov.group.current"), options: [{ value: current, label: current }] });
  return groups.filter((g) => g.options.length > 0);
}

/**
 * The models a veto can bar, grouped by provider: every model the registry knows, by its ref, whether or not it is ready
 * (a veto holds for when it is). The saved value is always among them; with no registry yet, Claude's models, by the
 * same refs the registry gives them.
 */
export function vetoModelOptions(list: ProviderHealth[], current: string): ModelGroup[] {
  const groups: ModelGroup[] = list.map((p) => ({
    label: p.name,
    options: p.models.map((m) => ({ value: m.ref, label: p.kind === "claude_cli" ? claudeLabel(m.id) : m.label })),
  }));
  if (!list.some((p) => p.kind === "claude_cli")) {
    groups.unshift({ label: "Claude", options: CLAUDE.map((id) => ({ value: `claude:${id}`, label: claudeLabel(id) })) });
  }
  const all = groups.flatMap((g) => g.options.map((o) => o.value));
  if (current && !all.includes(current)) groups.push({ label: tx("prov.group.current"), options: [{ value: current, label: current }] });
  return groups.filter((g) => g.options.length > 0);
}

/** What a model costs, in words: free, included in the plan, or dollars per million tokens. */
export function costText(cost: ModelCost, money: (v: number) => string): string {
  if (cost.kind === "free") return tx("prov.cost.free");
  if (cost.kind === "plan") return tx("prov.cost.plan");
  return fmt("prov.cost.metered", { input: money(cost.input_usd_per_mtok), output: money(cost.output_usd_per_mtok) });
}

/** The chip look of a state: ready, waiting, a problem, or not set up. */
export function stateTone(state: string): "ok" | "warn" | "bad" | "" {
  if (state === "ready" || state === "loaded" || state === "offered") return "ok";
  if (state === "downloading" || state === "limited" || state === "unreachable") return "warn";
  if (state === "missing" || state === "down" || state === "too_old" || state === "refused" || state === "not_offered") return "bad";
  return "";
}

/** The traits of a model as short words, in the order the panel shows them. */
export function traits(m: ModelHealth): string[] {
  return [
    tx(`prov.location.${m.location}`),
    tx(m.restricted ? "prov.restricted" : "prov.unrestricted"),
    tx(`prov.tier.${m.tier}`),
    tx(m.tools ? "prov.tools" : "prov.textOnly"),
  ];
}

/** Why a model cannot take work yet, as the core says it: Ollama down, a model downloading, a provider busy. */
const WAITS = ["downloading", "down", "busy", "unreachable"];

/** A task waiting for its model (`model|<model id>|<state>`), in words. */
export function modelWaitText(reason: string): string {
  const [, model = "", state = ""] = reason.split("|");
  return fmt(`status.modelWait.${WAITS.includes(state) ? state : "other"}`, { model });
}

/** Trina waiting for her model (`lead_model_wait|<model id>|<state>`), in words; no ids or codes reach the owner. */
export function leadModelWaitText(body: string): string {
  const [, , state = ""] = body.split("|");
  return tx(`notice.lead_model_wait.${WAITS.includes(state) ? state : "other"}`);
}

/** A model ref (`provider:id`, the id may hold colons) as people say it: Claude's by name, any other by its id. */
export function refName(ref: string): string {
  const at = ref.indexOf(":");
  if (at < 0) return modelName(ref);
  const id = ref.slice(at + 1);
  return ref.slice(0, at) === "claude" ? modelName(id) : id;
}

/**
 * The choices of the local model of "when usage runs out": "auto" first, then the local models. The stored value
 * is always among them, so the select never shows something it does not hold.
 */
export function localModelOptions(list: ProviderHealth[], current: string): ModelOption[] {
  const options: ModelOption[] = [{ value: "auto", label: tx("out.local.auto") }];
  for (const p of list.filter((p) => p.kind === "ollama")) {
    for (const m of p.models) {
      options.push({ value: m.ref, label: ready(m) || m.state === "unknown" ? m.label : `${m.label} (${tx(`prov.model.${m.state}`)})` });
    }
  }
  if (current && !options.some((o) => o.value === current)) options.push({ value: current, label: refName(current) });
  return options;
}

/**
 * The models that may stand in for Claude from another provider: neither Claude's nor on this computer, from a
 * provider that is connected, and that the provider offers.
 */
export function otherModelCandidates(list: ProviderHealth[]): ModelOption[] {
  return list
    .filter((p) => p.kind !== "claude_cli" && p.state === "ready")
    .flatMap((p) =>
      p.models.filter((m) => m.location !== "local" && m.state !== "not_offered").map((m) => ({ value: m.ref, label: `${p.name}: ${m.label}` })),
    );
}

/** What a chosen model is called: the registry's label when it knows the ref, else the ref as people say it. */
export function chosenModelName(list: ProviderHealth[], ref: string): string {
  for (const p of list) {
    const m = p.models.find((m) => m.ref === ref);
    if (m) return p.kind === "claude_cli" ? claudeLabel(m.id) : m.label;
  }
  return refName(ref);
}
