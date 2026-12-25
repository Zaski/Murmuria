import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { Avatar } from "./Avatar";
import { scriptOf } from "./Broken";
import type { Role } from "./people";

describe("a panel older than its core", () => {
  it("draws a role it does not know instead of breaking the page", () => {
    const html = renderToStaticMarkup(<Avatar role={"night_watch" as Role} />);
    expect(html).toContain(">N<");
    expect(html).toContain("night_watch");
  });

  it("knows the served build by the script its page loads", () => {
    const page = (name: string) =>
      `<script>const t = 1;</script><script type="module" crossorigin src="/assets/${name}.js"></script>`;
    expect(scriptOf(page("index-a"))).toBe("/assets/index-a.js");
    expect(scriptOf(page("index-b"))).not.toBe(scriptOf(page("index-a")));
    expect(scriptOf("<p>no panel</p>")).toBe("");
  });
});
