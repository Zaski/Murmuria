import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { api, type Setting } from "./api";
import { fmt, keysIn, t, txIn } from "./i18n";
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

function show(value: unknown, project?: number, source?: Setting["source"]) {
  vi.spyOn(api, "settings").mockResolvedValue([setting(value, source)]);
  vi.spyOn(api, "providers").mockResolvedValue([]);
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
  it("has its own section with the hint, and one row per veto", async () => {
    show(VETOES);
    expect(screen.getByRole("heading", { name: t("settings.vigia") })).toBeTruthy();
    expect(await screen.findByText(t("settings.vigia.hint"))).toBeTruthy();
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
    expect(["path", "package", "text"].map((k) => txIn("es", `settings.vigia.kind.${k}`))).toEqual(["Ruta", "Dependencia", "Texto"]);
    expect(["path", "package", "text"].map((k) => txIn("en", `settings.vigia.kind.${k}`))).toEqual(["Path", "Dependency", "Text"]);
    expect(txIn("es", "role.vigia")).toBe("Vigía");
    expect(txIn("en", "role.vigia")).toBe("Vigía");
  });
});
