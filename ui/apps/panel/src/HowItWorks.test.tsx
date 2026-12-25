import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { api } from "./api";
import { HowItWorks } from "./HowItWorks";
import { roleName } from "./people";

function show() {
  vi.spyOn(api, "settings").mockResolvedValue([]);
  vi.spyOn(api, "houseDepartments").mockResolvedValue([]);
  vi.spyOn(api, "projects").mockResolvedValue([]);
  const client = new QueryClient({ defaultOptions: { queries: { staleTime: Infinity, retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <HowItWorks />
    </QueryClientProvider>,
  );
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("how a task travels", () => {
  it("lists the head's review, then Visto, then Vigía, in that order", async () => {
    show();
    const steps = (await screen.findAllByRole("listitem")).filter((li) => li.classList.contains("how-step"));
    const names = steps.map((li) => li.querySelector("strong")?.textContent);
    expect(names).toEqual(["head", "starling", "head_review", "visto", "lookout", "coach", "integrator"].map(roleName));
  });

  it("describes Visto's lenses and Vigía's checks, and no longer mentions a final reviewer", async () => {
    const { container } = show();
    await screen.findAllByRole("listitem");
    const text = container.textContent ?? "";
    expect(text).not.toMatch(/revisor|reviewer/i);
    expect(text).not.toMatch(/revisión final|final review/i);
    expect(text).toMatch(/rendimiento|performance/i);
    expect(text).toMatch(/código limpio|clean code/i);
    expect(text).toMatch(/seguridad|security/i);
    expect(text).toMatch(/licencias|licences/i);
    expect(text).toMatch(/privacidad|privacy/i);
    expect(text).toMatch(/publicado|published/i);
  });
});
