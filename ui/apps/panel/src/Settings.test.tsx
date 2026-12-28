import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api, type ProviderHealth, type Setting } from "./api";
import { fmt, keysIn, t, tx, txIn } from "./i18n";
import { SettingsPanel } from "./Settings";

// The team table links to the department pages; no router is needed here.
vi.mock("@tanstack/react-router", () => ({
  Link: ({ children }: { children?: ReactNode }) => <a href="/">{children}</a>,
}));

const KEY = "vigia.vetoes";

const setting = (value: unknown, source: Setting["source"] = "global"): Setting => ({ key: KEY, value, source, inherited: [] });

const VETOES = [
  { kind: "path", value: "secrets/", note: "never in the repository" },
  { kind: "package", value: "left-pad", note: "" },
];

const model = (provider: string, id: string, label: string) => ({ provider, id, ref: `${provider}:${id}`, label });

const PROVIDERS = [
  { id: "claude", name: "Claude", kind: "claude_cli", models: [model("claude", "sonnet", "Sonnet"), model("claude", "opus", "Opus")] },
  { id: "ollama", name: "Ollama", kind: "ollama", models: [model("ollama", "qwen3:27b", "qwen3 27b")] },
] as unknown as ProviderHealth[];

function show(value: unknown, project?: number, source?: Setting["source"], extra: Setting[] = [], providers: ProviderHealth[] = []) {
  vi.spyOn(api, "settings").mockResolvedValue([setting(value, source), ...extra]);
  vi.spyOn(api, "providers").mockResolvedValue(providers);
  vi.spyOn(api, "departments").mockResolvedValue({ exposed: false, request: 0, departments: [] });
  const put = vi.spyOn(api, "putSetting").mockResolvedValue(undefined);
  const client = new QueryClient({ defaultOptions: { queries: { staleTime: Infinity, retry: false } } });
  render(
    <QueryClientProvider client={client}>
      <SettingsPanel project={project} />
    </QueryClientProvider>,
  );
  return put;
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("the owner's vetoes in Settings", () => {
  beforeEach(() => void (window.location.hash = "#vetoes"));
  it("has its own section with the hint, and one row per veto", async () => {
    show(VETOES);
    expect(screen.getByRole("heading", { name: t("settings.part.vetoes") })).toBeTruthy();
    // What Vigía does with the kind that is about to be added.
    expect(await screen.findByText(t("settings.vigia.does.path"))).toBeTruthy();
    fireEvent.change(screen.getByLabelText(t("settings.vigia.newKind")), { target: { value: "work" } });
    expect(screen.getByText(t("settings.vigia.does.work"))).toBeTruthy();
    expect((screen.getByLabelText(fmt("settings.vigia.valueOf", { n: 1 })) as HTMLInputElement).value).toBe("secrets/");
    expect((screen.getByLabelText(fmt("settings.vigia.noteOf", { n: 1 })) as HTMLInputElement).value).toBe("never in the repository");
    expect((screen.getByLabelText(fmt("settings.vigia.kindOf", { n: 2 })) as HTMLSelectElement).value).toBe("package");
    expect((screen.getByLabelText(fmt("settings.vigia.valueOf", { n: 2 })) as HTMLInputElement).value).toBe("left-pad");
  });

  it("says so when there are no vetoes", async () => {
    show([]);
    expect(await screen.findByText(t("settings.vigia.none"))).toBeTruthy();
  });

  it("adds a veto and saves the whole list", async () => {
    const put = show(VETOES);
    const add = await screen.findByRole("button", { name: t("settings.vigia.add") });
    expect((add as HTMLButtonElement).disabled).toBe(true);
    fireEvent.change(screen.getByLabelText(t("settings.vigia.newKind")), { target: { value: "text" } });
    fireEvent.change(screen.getByLabelText(t("settings.vigia.newValue")), { target: { value: "  api_key  " } });
    fireEvent.change(screen.getByLabelText(t("settings.vigia.newNote")), { target: { value: "no keys in code" } });
    fireEvent.click(add);
    await waitFor(() =>
      expect(put).toHaveBeenCalledWith(KEY, [...VETOES, { kind: "text", value: "api_key", note: "no keys in code" }], undefined),
    );
  });

  it("edits a veto's kind at once and its value when the field loses focus", async () => {
    const put = show(VETOES);
    fireEvent.change(await screen.findByLabelText(fmt("settings.vigia.kindOf", { n: 1 })), { target: { value: "text" } });
    await waitFor(() => expect(put).toHaveBeenCalledWith(KEY, [{ ...VETOES[0], kind: "text" }, VETOES[1]], undefined));

    const value = screen.getByLabelText(fmt("settings.vigia.valueOf", { n: 2 }));
    fireEvent.change(value, { target: { value: "is-odd" } });
    expect(put).toHaveBeenCalledTimes(1);
    fireEvent.blur(value);
    await waitFor(() => expect(put).toHaveBeenLastCalledWith(KEY, [VETOES[0], { ...VETOES[1], value: "is-odd" }], undefined));
  });

  it("edits the note with Enter, and an emptied value goes back instead of saving", async () => {
    const put = show(VETOES);
    const note = await screen.findByLabelText(fmt("settings.vigia.noteOf", { n: 2 }));
    fireEvent.change(note, { target: { value: "unmaintained" } });
    fireEvent.keyDown(note, { key: "Enter" });
    await waitFor(() => expect(put).toHaveBeenCalledWith(KEY, [VETOES[0], { ...VETOES[1], note: "unmaintained" }], undefined));

    put.mockClear();
    const value = screen.getByLabelText(fmt("settings.vigia.valueOf", { n: 1 })) as HTMLInputElement;
    fireEvent.change(value, { target: { value: "   " } });
    fireEvent.blur(value);
    expect(value.value).toBe("secrets/");
    expect(put).not.toHaveBeenCalled();
  });

  it("removes a veto and saves what is left", async () => {
    const put = show(VETOES);
    fireEvent.click(await screen.findByRole("button", { name: fmt("settings.vigia.removeOf", { n: 1 }) }));
    await waitFor(() => expect(put).toHaveBeenCalledWith(KEY, [VETOES[1]], undefined));
  });

  it("saves to the project, and a project's own list can go back to the global one", async () => {
    const put = show(VETOES, 7, "project");
    fireEvent.click(await screen.findByRole("button", { name: fmt("settings.vigia.removeOf", { n: 2 }) }));
    await waitFor(() => expect(put).toHaveBeenCalledWith(KEY, [VETOES[0]], 7));
    put.mockClear();
    fireEvent.click(screen.getAllByRole("button", { name: t("settings.useGlobal") }).at(-1)!);
    await waitFor(() => expect(put).toHaveBeenCalledWith(KEY, null, 7));
  });

  it("ignores entries the core would refuse instead of breaking the page", async () => {
    show([{ kind: "colour", value: "red", note: "" }, { kind: "path", value: "", note: "" }, VETOES[0], "junk"]);
    expect(await screen.findByLabelText(fmt("settings.vigia.valueOf", { n: 1 }))).toBeTruthy();
    expect(screen.queryByLabelText(fmt("settings.vigia.valueOf", { n: 2 }))).toBeNull();
  });

  it("adds a kind of work no model will do, typed as free text", async () => {
    const put = show(VETOES);
    const add = await screen.findByRole("button", { name: t("settings.vigia.add") });
    fireEvent.change(screen.getByLabelText(t("settings.vigia.newKind")), { target: { value: "work" } });
    const value = screen.getByLabelText(t("settings.vigia.newValue")) as HTMLInputElement;
    expect(value.placeholder).toBe(t("settings.vigia.placeholder.work"));
    expect(txIn("es", "settings.vigia.placeholder.work")).toBe("trabajo que ningún modelo hará");
    fireEvent.change(value, { target: { value: "  scraping personal data " } });
    fireEvent.click(add);
    await waitFor(() => expect(put).toHaveBeenCalledWith(KEY, [...VETOES, { kind: "work", value: "scraping personal data", note: "" }], undefined));
  });

  it("adds a model veto by choosing among the registry's models", async () => {
    const put = show(VETOES, undefined, undefined, [], PROVIDERS);
    const add = (await screen.findByRole("button", { name: t("settings.vigia.add") })) as HTMLButtonElement;
    fireEvent.change(screen.getByLabelText(t("settings.vigia.newKind")), { target: { value: "model" } });
    const choice = (await screen.findByLabelText(t("settings.vigia.newValue"))) as HTMLSelectElement;
    expect(choice.tagName).toBe("SELECT");
    // Nothing is chosen yet, so there is nothing to add.
    expect(choice.value).toBe("");
    expect(add.disabled).toBe(true);
    await waitFor(() => expect([...choice.options].map((o) => o.value)).toEqual(["", "claude:sonnet", "claude:opus", "ollama:qwen3:27b"]));
    expect([...choice.options].map((o) => o.textContent)).toContain("qwen3 27b");
    fireEvent.change(choice, { target: { value: "ollama:qwen3:27b" } });
    expect(add.disabled).toBe(false);
    fireEvent.click(add);
    await waitFor(() => expect(put).toHaveBeenCalledWith(KEY, [...VETOES, { kind: "model", value: "ollama:qwen3:27b", note: "" }], undefined));
  });

  it("clears what was typed when the kind changes to or from a model", async () => {
    show(VETOES, undefined, undefined, [], PROVIDERS);
    await screen.findByRole("button", { name: t("settings.vigia.add") });
    fireEvent.change(screen.getByLabelText(t("settings.vigia.newValue")), { target: { value: "left-pad" } });
    fireEvent.change(screen.getByLabelText(t("settings.vigia.newKind")), { target: { value: "model" } });
    expect((screen.getByLabelText(t("settings.vigia.newValue")) as HTMLSelectElement).value).toBe("");
    fireEvent.change(screen.getByLabelText(t("settings.vigia.newKind")), { target: { value: "text" } });
    expect((screen.getByLabelText(t("settings.vigia.newValue")) as HTMLInputElement).value).toBe("");
  });

  it("shows a saved model veto as a select that saves at once, keeping a model the registry no longer lists", async () => {
    const list = [...VETOES, { kind: "model", value: "claude:opus", note: "" }, { kind: "model", value: "ollama:gone", note: "" }];
    const put = show(list, undefined, undefined, [], PROVIDERS);
    const known = (await screen.findByLabelText(fmt("settings.vigia.valueOf", { n: 3 }))) as HTMLSelectElement;
    expect(known.value).toBe("claude:opus");
    const gone = screen.getByLabelText(fmt("settings.vigia.valueOf", { n: 4 })) as HTMLSelectElement;
    expect(gone.value).toBe("ollama:gone");
    fireEvent.change(known, { target: { value: "claude:sonnet" } });
    await waitFor(() => expect(put).toHaveBeenCalledWith(KEY, [...list.slice(0, 2), { kind: "model", value: "claude:sonnet", note: "" }, list[3]], undefined));
  });

  it("waits for a model when a saved typed veto becomes a model veto, and keeps the old one if none is chosen", async () => {
    const put = show(VETOES, undefined, undefined, [], PROVIDERS);
    fireEvent.change(await screen.findByLabelText(fmt("settings.vigia.kindOf", { n: 2 })), { target: { value: "model" } });
    const choice = screen.getByLabelText(fmt("settings.vigia.valueOf", { n: 2 })) as HTMLSelectElement;
    // `left-pad` means nothing as a model: nothing is saved until one is chosen.
    expect(choice.value).toBe("");
    expect(put).not.toHaveBeenCalled();
    fireEvent.blur(choice);
    expect((screen.getByLabelText(fmt("settings.vigia.kindOf", { n: 2 })) as HTMLSelectElement).value).toBe("package");
    expect((screen.getByLabelText(fmt("settings.vigia.valueOf", { n: 2 })) as HTMLInputElement).value).toBe("left-pad");
    fireEvent.change(screen.getByLabelText(fmt("settings.vigia.kindOf", { n: 2 })), { target: { value: "model" } });
    fireEvent.change(await screen.findByLabelText(fmt("settings.vigia.valueOf", { n: 2 })), { target: { value: "claude:opus" } });
    await waitFor(() => expect(put).toHaveBeenCalledWith(KEY, [VETOES[0], { kind: "model", value: "claude:opus", note: "" }], undefined));
  });

  it("asks for new text when a model veto becomes a typed one, instead of saving the model's ref", async () => {
    const list = [{ kind: "model", value: "claude:opus", note: "" }];
    const put = show(list, undefined, undefined, [], PROVIDERS);
    fireEvent.change(await screen.findByLabelText(fmt("settings.vigia.kindOf", { n: 1 })), { target: { value: "text" } });
    const value = screen.getByLabelText(fmt("settings.vigia.valueOf", { n: 1 })) as HTMLInputElement;
    expect(value.value).toBe("");
    expect(value.placeholder).toBe(t("settings.vigia.placeholder.text"));
    fireEvent.blur(screen.getByLabelText(fmt("settings.vigia.noteOf", { n: 1 })));
    expect(put).not.toHaveBeenCalled();
    fireEvent.change(value, { target: { value: "BEGIN PRIVATE KEY" } });
    fireEvent.blur(value);
    await waitFor(() => expect(put).toHaveBeenCalledWith(KEY, [{ kind: "text", value: "BEGIN PRIVATE KEY", note: "" }], undefined));
  });

  it("saves a change of kind between typed kinds at once, with the value as it is", async () => {
    const put = show(VETOES);
    fireEvent.change(await screen.findByLabelText(fmt("settings.vigia.kindOf", { n: 2 })), { target: { value: "text" } });
    await waitFor(() => expect(put).toHaveBeenCalledWith(KEY, [VETOES[0], { kind: "text", value: "left-pad", note: "" }], undefined));
  });

  it("offers Claude's models by the same refs before and after the registry answers", async () => {
    show([{ kind: "model", value: "claude:opus", note: "" }]);
    const choice = (await screen.findByLabelText(fmt("settings.vigia.valueOf", { n: 1 }))) as HTMLSelectElement;
    expect(choice.value).toBe("claude:opus");
    const values = [...choice.options].map((o) => o.value);
    expect(values).toContain("claude:sonnet");
    expect(values.every((v) => v.startsWith("claude:"))).toBe(true);
    // The saved one is among Claude's, not shown again as a model the registry no longer lists.
    expect(values.filter((v) => v === "claude:opus")).toHaveLength(1);
  });

  it("speaks both languages, with the kinds named as asked", () => {
    const es = keysIn("es", "settings.vigia").sort();
    expect(keysIn("en", "settings.vigia").sort()).toEqual(es);
    for (const k of es) {
      for (const l of ["es", "en"] as const) {
        expect(txIn(l, k).trim()).not.toBe("");
        expect(txIn(l, k)).not.toContain("·");
        expect(txIn(l, k)).not.toMatch(/\b[A-ZÁÉÍÓÚÑ]{3,}\b/);
      }
    }
    expect(txIn("es", "settings.vigia")).toBe("Tus límites");
    expect(txIn("en", "settings.vigia")).toBe("Your limits");
    const kinds = ["path", "package", "text", "work", "model"];
    expect(kinds.map((k) => txIn("es", `settings.vigia.kind.${k}`))).toEqual(["Ruta", "Dependencia", "Texto", "Trabajo", "Modelo"]);
    expect(kinds.map((k) => txIn("en", `settings.vigia.kind.${k}`))).toEqual(["Path", "Dependency", "Text", "Work", "Model"]);
    expect(txIn("es", "role.vigia")).toBe("Vigía");
    expect(txIn("en", "role.vigia")).toBe("Vigía");
  });
});

describe("what happens when a model with restrictions refuses", () => {
  beforeEach(() => void (window.location.hash = "#models"));
  const refusals = (value: unknown): Setting => ({ key: "models.refusals", value, source: "default", inherited: "reroute" });

  it("is one choice of three, each with a line saying what it does", async () => {
    const put = show([], undefined, undefined, [refusals("reroute")]);
    const select = (await screen.findByLabelText(t("settings.models.refusals"))) as HTMLSelectElement;
    expect([...select.options].map((o) => [o.value, o.textContent])).toEqual(
      ["reroute", "ask", "never"].map((v) => [v, tx(`settings.models.refusals.${v}`)]),
    );
    expect(txIn("es", "settings.models.refusals.reroute")).toBe("Pasar a un modelo sin restricciones");
    expect(txIn("es", "settings.models.refusals.ask")).toBe("Preguntarme");
    expect(txIn("es", "settings.models.refusals.never")).toBe("No pasarlas");
    expect(select.value).toBe("reroute");
    expect(screen.getByText(t("settings.models.refusals.reroute.hint"))).toBeTruthy();
    fireEvent.change(select, { target: { value: "never" } });
    await waitFor(() => expect(put).toHaveBeenCalledWith("models.refusals", "never", undefined));
  });

  it("shows the line of the choice held, and falls back to the default for an unknown value", async () => {
    show([], undefined, undefined, [refusals("ask")]);
    expect(await screen.findByText(t("settings.models.refusals.ask.hint"))).toBeTruthy();
    cleanup();
    show([], undefined, undefined, [refusals("sometimes")]);
    expect(await screen.findByText(t("settings.models.refusals.reroute.hint"))).toBeTruthy();
  });

  it("speaks both languages", () => {
    for (const l of ["es", "en"] as const) {
      for (const k of ["", ".reroute", ".ask", ".never", ".reroute.hint", ".ask.hint", ".never.hint"]) {
        const text = txIn(l, `settings.models.refusals${k}`);
        expect(text).not.toBe(`settings.models.refusals${k}`);
        expect(text).not.toContain("·");
      }
    }
    expect(keysIn("en", "settings.models").sort()).toEqual(keysIn("es", "settings.models").sort());
  });
});
