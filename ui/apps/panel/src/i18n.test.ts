import { describe, expect, it } from "vitest";
import { ago, t, tx, txIn } from "./i18n";
import { ROLES } from "./people";

describe("i18n", () => {
  it("says now for the last seconds and a relative time within the week", () => {
    expect(ago(Date.now())).toBe(t("time.now"));
    expect(ago(Date.now() - 5 * 60_000)).toMatch(/5/);
  });
  it("switches to a date after a week", () => {
    expect(ago(Date.now() - 9 * 86_400_000)).not.toMatch(/hace|ago/);
  });
  it("has texts for the architect's stage, plan and settings", () => {
    for (const k of ["stage.planning", "task.plan", "settings.architect.enabled", "settings.architect.model"]) {
      expect(tx(k)).not.toBe(k);
    }
  });
  it("has texts for every role, and for the briefer's, final reviewer's and coach's stages and settings", () => {
    for (const r of Object.keys(ROLES)) expect(tx(`role.${r}`)).not.toBe(`role.${r}`);
    for (const k of [
      "stage.briefing",
      "stage.final_review",
      "task.brief",
      "task.unreviewed",
      "lessons.title",
      "settings.briefer.enabled",
      "settings.briefer.model",
      "settings.final_reviewer.enabled",
      "settings.final_reviewer.model",
      "settings.coach.enabled",
      "settings.coach.model",
    ]) {
      expect(tx(k)).not.toBe(k);
    }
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
        "not_queued",
        "awaiting_approval",
        "no_folder",
        "project_paused",
        "provider_limit",
        "cap",
        "capOpen",
        "dependencies",
        "project_busy",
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
