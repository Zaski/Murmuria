import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { api, ApiFailure, type Term } from "./api";
import { fmt, keysIn, t, txIn } from "./i18n";
import { Glossary } from "./Glossary";

const term = (over: Partial<Term>): Term => ({
  id: 1,
  project_id: 1,
  term: "la tienda",
  meaning: "la tienda online de la panadería",
  learned_in: 14,
  written_by: "trina",
  uses: 2,
  last_used_at: null,
  created_at: 0,
  updated_at: 0,
  ...over,
});

const TERMS = [term({}), term({ id: 2, term: "las de siempre", meaning: "las tartas fijas de la carta", written_by: "owner", learned_in: null })];

function show() {
  const client = new QueryClient({ defaultOptions: { queries: { staleTime: Infinity, retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <Glossary project={1} listed onList={() => {}} onClose={() => {}} />
    </QueryClientProvider>,
  );
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("the owner's glossary", () => {
  it("lists each word with its meaning and where it came from", async () => {
    vi.spyOn(api, "glossary").mockResolvedValue(TERMS);
    show();
    const first = await screen.findByRole("button", { name: fmt("glossary.editOne", { term: "la tienda" }) });
    expect(first.textContent).toContain("la tienda online de la panadería");
    expect(first.textContent).toContain(fmt("glossary.learned", { code: "R-14" }));
    const second = screen.getByRole("button", { name: fmt("glossary.editOne", { term: "las de siempre" }) });
    expect(second.textContent).toContain(t("glossary.owner"));
  });

  it("says when there is nothing yet", async () => {
    vi.spyOn(api, "glossary").mockResolvedValue([]);
    show();
    expect(await screen.findByText(t("glossary.empty"))).toBeTruthy();
  });

  it("edits an entry in place and saves the owner's fix", async () => {
    vi.spyOn(api, "glossary").mockResolvedValue(TERMS);
    const patch = vi.spyOn(api, "patchTerm").mockResolvedValue(term({ meaning: "la tienda de la web", written_by: "owner" }));
    show();
    fireEvent.click(await screen.findByRole("button", { name: fmt("glossary.editOne", { term: "la tienda" }) }));
    const meaning = screen.getByLabelText(t("glossary.meaning"));
    fireEvent.change(meaning, { target: { value: "  la tienda de la web " } });
    fireEvent.click(screen.getByRole("button", { name: t("glossary.save") }));
    await waitFor(() => expect(patch).toHaveBeenCalledWith(1, { term: "la tienda", meaning: "la tienda de la web" }));
    await waitFor(() => expect(screen.queryByLabelText(t("glossary.meaning"))).toBeNull());
  });

  it("says so when the word is already there", async () => {
    vi.spyOn(api, "glossary").mockResolvedValue(TERMS);
    vi.spyOn(api, "addTerm").mockRejectedValue(new ApiFailure(409, "exists", "term"));
    show();
    fireEvent.click(await screen.findByRole("button", { name: new RegExp(t("glossary.add")) }));
    fireEvent.change(screen.getByLabelText(t("glossary.term")), { target: { value: "La Tienda" } });
    fireEvent.change(screen.getByLabelText(t("glossary.meaning")), { target: { value: "otra cosa" } });
    fireEvent.click(screen.getByRole("button", { name: t("glossary.save") }));
    expect((await screen.findByRole("alert")).textContent).toBe(t("glossary.exists"));
    expect(api.addTerm).toHaveBeenCalledWith(1, { term: "La Tienda", meaning: "otra cosa" });
  });

  it("removes an entry", async () => {
    vi.spyOn(api, "glossary").mockResolvedValue(TERMS);
    const remove = vi.spyOn(api, "deleteTerm").mockResolvedValue(undefined);
    show();
    fireEvent.click(await screen.findByRole("button", { name: fmt("glossary.editOne", { term: "las de siempre" }) }));
    fireEvent.click(screen.getByRole("button", { name: new RegExp(t("glossary.delete")) }));
    await waitFor(() => expect(remove).toHaveBeenCalledWith(2));
  });

  it("speaks both languages", () => {
    const es = keysIn("es", "glossary.").sort();
    expect(keysIn("en", "glossary.").sort()).toEqual(es);
    for (const k of es) expect(txIn("es", k)).not.toBe(txIn("en", k));
  });
});
