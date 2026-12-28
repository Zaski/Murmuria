import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { t } from "./i18n";
import { partChanged, Side, useCut, usePart } from "./Side";

function Page() {
  const [open, setOpen] = usePart(["one", "two", "old"], "one");
  return (
    <Side
      label="Parts"
      open={open}
      onOpen={setOpen}
      groups={[
        { key: "a", title: "First", parts: [{ key: "one", title: "One" }, { key: "two", title: "Two" }] },
        { key: "b", title: "Past", folded: true, parts: [{ key: "old", title: "Old" }] },
      ]}
    >
      <p>open: {open}</p>
    </Side>
  );
}
const at = (hash: string) => act(() => {
  window.location.hash = hash;
  partChanged();
});

afterEach(() => {
  cleanup();
  window.location.hash = "";
});

describe("a page with parts", () => {
  it("keeps the open part in the address, so a link can name it", () => {
    render(<Page />);
    expect(screen.getByText("open: one")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Two" }));
    expect(window.location.hash).toBe("#two");
    expect(screen.getByRole("button", { name: "Two", current: "page" })).toBeTruthy();
    at("#one");
    expect(screen.getByText("open: one")).toBeTruthy();
  });

  it("opens the first part for an address that names none of them", () => {
    window.location.hash = "#gone";
    render(<Page />);
    expect(screen.getByText("open: one")).toBeTruthy();
  });

  it("keeps a folded group closed until it is pressed or its part opens", () => {
    render(<Page />);
    expect(screen.queryByRole("button", { name: "Old" })).toBeNull();
    at("#old");
    expect(screen.getByRole("button", { name: "Old", current: "page" })).toBeTruthy();
  });
});

describe("a long list", () => {
  function Long() {
    const { shown, more } = useCut(Array.from({ length: 9 }, (_, i) => i), 3);
    return (
      <>
        <output>{shown.length}</output>
        {more}
      </>
    );
  }
  it("shows a few and the rest when asked, until none is left", () => {
    render(<Long />);
    expect(screen.getByRole("status").textContent).toBe("3");
    fireEvent.click(screen.getByRole("button", { name: `${t("side.more")} 6` }));
    expect(screen.getByRole("status").textContent).toBe("9");
    expect(screen.queryByRole("button")).toBeNull();
  });
});
