import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { Updating } from "./App";
import { count, t } from "./i18n";

afterEach(cleanup);

it("says a new version waits for the work under way, and how much is left", () => {
  const { rerender } = render(<Updating working={2} />);
  expect(screen.getByRole("status").textContent).toContain(count("app.updating.waits", 2));
  rerender(<Updating working={0} />);
  expect(screen.getByRole("status").textContent).toContain(t("app.updating.now"));
});
