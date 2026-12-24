import { describe, expect, it } from "vitest";
import type { ModelHealth, ProviderHealth } from "./api";
import { costText, modelOptions, stateTone, traits } from "./registry";

const model = (provider: string, id: string, ref: string, state: ModelHealth["state"], extra: Partial<ModelHealth> = {}): ModelHealth => ({
  provider,
  id,
  ref,
  label: id,
  location: provider === "ollama" ? "local" : "remote",
  restricted: true,
  tier: 3,
  cost: provider === "ollama" ? { kind: "free" } : provider === "claude" ? { kind: "plan" } : { kind: "metered", input_usd_per_mtok: 1.25, output_usd_per_mtok: 10 },
  tools: provider === "claude" || provider === "ollama",
  state,
  ...extra,
});

const provider = (id: string, kind: ProviderHealth["kind"], state: ProviderHealth["state"], models: ModelHealth[]): ProviderHealth => ({
  id,
  name: id === "openai" ? "OpenAI" : id === "ollama" ? "Ollama" : id === "claude" ? "Claude" : id,
  kind,
  location: kind === "ollama" ? "local" : "remote",
  needs_key: kind === "openai_compatible",
  has_key: state !== "not_connected",
  key_hint: null,
  state,
  version: null,
  limit_until: null,
  models,
});

const list: ProviderHealth[] = [
  provider("claude", "claude_cli", "ready", ["fable", "opus", "sonnet", "haiku"].map((m) => model("claude", m, m, "ready"))),
  provider("ollama", "ollama", "ready", [
    model("ollama", "qwen3.8:27b", "ollama:qwen3.8:27b", "loaded", { label: "Qwen 3.8 27B" }),
    model("ollama", "huihui_ai/qwen3.8-abliterated:27b", "ollama:huihui_ai/qwen3.8-abliterated:27b", "downloading", {
      label: "Qwen 3.8 27B abliterated",
      restricted: false,
      tier: 1,
    }),
  ]),
  provider("openai", "openai_compatible", "ready", [
    model("openai", "gpt-5", "openai:gpt-5", "offered", { label: "GPT-5" }),
    model("openai", "gpt-5-mini", "openai:gpt-5-mini", "not_offered", { label: "GPT-5 mini" }),
  ]),
  provider("gemini", "openai_compatible", "not_connected", [model("gemini", "gemini-2.5-pro", "gemini:gemini-2.5-pro", "unknown")]),
];

const values = (groups: ReturnType<typeof modelOptions>) => groups.flatMap((g) => g.options.map((o) => o.value));

describe("model choices", () => {
  it("offers Claude and the local models to a role with tools, never a provider without them", () => {
    const groups = modelOptions(list, "builder", "sonnet");
    expect(values(groups)).toEqual([
      "fable",
      "opus",
      "sonnet",
      "haiku",
      "ollama:qwen3.8:27b",
      "ollama:huihui_ai/qwen3.8-abliterated:27b",
    ]);
    const local = groups[1].options;
    expect(local[0].label).toBe("Qwen 3.8 27B");
    expect(local[1].label).toMatch(/^Qwen 3\.8 27B abliterated \(.+\)$/);
  });

  it("adds a connected provider's offered models for the briefer and the coach", () => {
    for (const role of ["briefer", "coach"]) {
      const v = values(modelOptions(list, role, "sonnet"));
      expect(v).toContain("openai:gpt-5");
      expect(v).not.toContain("openai:gpt-5-mini");
      expect(v.some((x) => x.startsWith("gemini:"))).toBe(false);
    }
  });

  it("always keeps the stored value, and works before the registry loads", () => {
    const kept = modelOptions(list, "builder", "claude-opus-4-1");
    expect(kept.at(-1)?.options).toEqual([{ value: "claude-opus-4-1", label: "claude-opus-4-1" }]);
    const remote = modelOptions(list, "builder", "openai:gpt-5");
    expect(values(remote)).toContain("openai:gpt-5");
    expect(values(modelOptions([], "lead", "sonnet"))).toEqual(["fable", "opus", "sonnet", "haiku"]);
  });
});

describe("traits and states", () => {
  it("words each cost, trait and state", () => {
    const money = (v: number) => `$${v}`;
    expect(costText({ kind: "metered", input_usd_per_mtok: 1.25, output_usd_per_mtok: 10 }, money)).toContain("$1.25");
    expect(costText({ kind: "free" }, money)).not.toBe(costText({ kind: "plan" }, money));
    const words = traits(list[1].models[1]);
    expect(words).toHaveLength(4);
    expect(words.every((w) => !w.startsWith("prov."))).toBe(true);
    expect(stateTone("loaded")).toBe("ok");
    expect(stateTone("downloading")).toBe("warn");
    expect(stateTone("down")).toBe("bad");
    expect(stateTone("not_connected")).toBe("");
  });
});
