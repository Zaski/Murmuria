import { describe, expect, it } from "vitest";
import { ago, keysIn, t, tx, txIn } from "./i18n";
import { ROLES } from "./people";

describe("i18n", () => {
  it("says now for the last seconds and a relative time within the week", () => {
    expect(ago(Date.now())).toBe(t("time.now"));
    expect(ago(Date.now() - 5 * 60_000)).toMatch(/5/);
  });
  it("switches to a date after a week", () => {
    expect(ago(Date.now() - 9 * 86_400_000)).not.toMatch(/hace|ago/);
  });
  it("has texts for a task's plan", () => {
    for (const k of ["task.plan", "task.headPlan"]) {
      expect(tx(k)).not.toBe(k);
    }
  });
  it("has texts for every role, the head's and starling's stages and settings, and the work order sheet", () => {
    for (const r of Object.keys(ROLES)) expect(tx(`role.${r}`)).not.toBe(`role.${r}`);
    for (const k of [
      "stage.ordering",
      "stage.ordered",
      "stage.asked",
      "stage.reporting",
      "stage.visto",
      "stage.ruling",
      "stage.dropped",
      "task.headPlan",
      "task.unreviewed",
      "lessons.title",
      "order.title",
      "order.formation.solo",
      "order.starlings.one",
      "order.rounds.other",
      "settings.starling.model",
      "settings.tools.heads_may_choose",
      "settings.visto.model",
      "settings.coach.model",
    ]) {
      expect(tx(k)).not.toBe(k);
    }
  });
  it("has no text left for the stages and roles work orders replaced", () => {
    for (const k of [
      "role.product_head",
      "role.architect",
      "role.briefer",
      "role.builder",
      "role.reviewer",
      "team.does.briefer",
      "team.does.reviewer",
      "stage.reviewing",
      "stage.briefing",
      "stage.planning",
      "stage.reviewing_product",
      "stage.final_review",
      "task.brief",
      "settings.architect.model",
      "settings.briefer.model",
      "settings.builder.model",
      "settings.tools.architect_may_choose",
    ]) {
      expect(tx(k)).toBe(k);
    }
  });
});

describe("the organisation's words", () => {
  const HOUSE = [
    "service",
    "direction",
    "product",
    "engineering",
    "uiux",
    "research",
    "art",
    "audiovisual",
    "gamedesign",
    "content",
    "docs",
    "quality",
    "security",
    "improvement",
    "operations",
    "analytics",
  ];
  it("exist in Spanish and in English, with no shouting or decorative dots", () => {
    for (const prefix of ["dept.", "area.", "spec.", "activation.", "org.", "deptboard."]) {
      const es = keysIn("es", prefix).sort();
      expect(es.length).toBeGreaterThan(0);
      expect(keysIn("en", prefix).sort()).toEqual(es);
      for (const k of es)
        for (const l of ["es", "en"] as const) {
          expect(txIn(l, k).trim()).not.toBe("");
          expect(txIn(l, k)).not.toContain("·");
          expect(txIn(l, k)).not.toMatch(/\b[A-ZÁÉÍÓÚÑ]{4,}\b/);
        }
    }
    // The sixteen house departments and no old label; the 61 specialties; the four areas and five activations.
    expect(keysIn("es", "dept.").sort()).toEqual([...HOUSE.map((d) => `dept.${d}`), "dept.none"].sort());
    expect(keysIn("es", "spec.")).toHaveLength(61);
    for (const k of keysIn("es", "spec.")) expect(HOUSE).toContain(k.split(".")[1]);
    expect(keysIn("es", "area.").sort()).toEqual(["area.care", "area.coordinate", "area.create", "area.operate"]);
    expect(keysIn("es", "activation.")).toHaveLength(5);
    for (const k of ["tab.team", "team.byDepartment", "deptboard.title", "deptboard.empty"]) for (const l of ["es", "en"] as const) expect(txIn(l, k)).not.toBe(k);
  });
  it("name departments differently in each language where the languages differ", () => {
    const same = new Set(["uiux", "audiovisual", "gamedesign"]);
    for (const d of HOUSE) {
      const [es, en] = [txIn("es", `dept.${d}`), txIn("en", `dept.${d}`)];
      if (same.has(d)) expect(es).toBe(en);
      else expect(es).not.toBe(en);
    }
    expect(txIn("es", "dept.art")).toBe("Arte visual");
    expect(txIn("en", "dept.art")).toBe("Visual art");
    expect(txIn("es", "settings.team")).toBe("Modelos del equipo");
    expect(txIn("en", "settings.team")).toBe("Team models");
  });
});

describe("the controls' words", () => {
  it("exist in Spanish and in English", () => {
    const keys = [
      "task.reject",
      "task.retry",
      "task.delete",
      "task.runNow",
      "task.failed",
      "task.back",
      "task.reject.title",
      "task.reject.intro",
      "task.reject.comment",
      "task.reject.send",
      "task.retry.title",
      "task.retry.intro",
      "task.retry.fromZero",
      "task.retry.send",
      "task.delete.title",
      "task.delete.alone",
      "task.delete.deps",
      "task.delete.send",
      "task.redo",
      "task.redo.title",
      "task.redo.intro",
      "task.redo.continue",
      "task.redo.continueHint",
      "task.redo.scratch",
      "task.redo.scratchHint",
      "task.redo.send",
      ...[
        "task.integration",
        "task.integration.pending",
        "task.integration.integrated",
        "task.integration.failed",
        "task.integration.kept",
        "task.pause.main_busy",
        "task.pause.main_moved",
        "stage.integrating",
        "role.integrator",
        "team.does.integrator",
        "settings.integration",
        "settings.integration.enabled",
        "settings.integration.push",
        "settings.integration.checks",
        "settings.integration.checksHint",
        "settings.integration.checksNone",
        "settings.integration.checkDir",
        "settings.integration.checkRun",
      ],
      ...[
        "not_queued",
        "awaiting_approval",
        "no_folder",
        "project_paused",
        "provider_limit",
        "cap",
        "capOpen",
        "dependencies",
        "project_busy",
        "waits_for_integration",
        "parallel_full",
        "task_running",
        "not_found",
        "invalid",
        "invalid_json",
        "not_approved",
        "use_retry",
      ].map((c) => `run.why.${c}`),
    ];
    for (const k of keys) {
      expect(tx(k)).not.toBe(k);
      for (const l of ["es", "en"] as const) {
        expect(txIn(l, k)).not.toBe(k);
        expect(txIn(l, k)).not.toContain("·");
        expect(txIn(l, k)).not.toMatch(/\b[A-ZÁÉÍÓÚÑ]{3,}\b/);
      }
    }
  });

  it("say in each language that a finished task comes back with redo, and only the backlog keeps reopen", () => {
    const es = txIn("es", "run.why.use_retry");
    const en = txIn("en", "run.why.use_retry");
    expect(es).not.toBe(en);
    expect(es).toContain(txIn("es", "task.redo"));
    expect(en).toContain(txIn("en", "task.redo"));
    expect(tx("task.reopen")).toBe("task.reopen");
    for (const l of ["es", "en"] as const) expect(txIn(l, "backlog.reopen")).not.toBe("backlog.reopen");
  });
});

describe("the providers' words", () => {
  const states = ["ready", "missing", "limited", "down", "too_old", "not_connected", "refused", "unreachable"];
  const models = ["ready", "loaded", "downloading", "missing", "offered", "not_offered", "unknown"];
  const waits = ["downloading", "down", "busy", "unreachable", "other"];
  const keys = [
    "prov.title",
    "prov.hint",
    "prov.loadError",
    "prov.checkNow",
    "prov.checking",
    "prov.version",
    "prov.state.limitedUntil",
    ...["claude_cli", "ollama", "openai_compatible"].map((k) => `prov.kind.${k}`),
    ...states.map((s) => `prov.state.${s}`),
    ...states.filter((s) => s !== "ready").map((s) => `prov.stateHint.${s}`),
    ...models.map((s) => `prov.model.${s}`),
    "prov.location.local",
    "prov.location.remote",
    "prov.restricted",
    "prov.unrestricted",
    "prov.tools",
    "prov.textOnly",
    ...[1, 2, 3, 4, 5].map((n) => `prov.tier.${n}`),
    "prov.cost.free",
    "prov.cost.plan",
    "prov.cost.metered",
    ...["saved", "none", "placeholder", "save", "remove", "error", "where"].map((k) => `prov.key.${k}`),
    "prov.group.local",
    "prov.group.current",
    "team.modelsHint",
    ...waits.map((s) => `status.modelWait.${s}`),
    ...waits.map((s) => `notice.lead_model_wait.${s}`),
  ];
  it("exist in Spanish and in English, without separators or shouting", () => {
    for (const k of keys) {
      for (const l of ["es", "en"] as const) {
        const text = txIn(l, k);
        expect(text, `${l} ${k}`).not.toBe(k);
        expect(text, `${l} ${k}`).not.toContain("·");
        expect(text.match(/\b[A-ZÁÉÍÓÚÑ]{2,}\b/g) ?? [], `${l} ${k}`).toEqual([]);
      }
      if (!["prov.version", "prov.group.local"].includes(k) && !k.startsWith("prov.tier.")) {
        expect(txIn("es", k), k).not.toBe(txIn("en", k));
      }
    }
  });
});
