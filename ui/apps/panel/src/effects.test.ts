import { describe, expect, it } from "vitest";

const sources = import.meta.glob("./*.{ts,tsx}", { query: "?raw", import: "default", eager: true }) as Record<string, string>;

describe("effects", () => {
  // What an effect returns is called when it ends. A call written without braces returns whatever it gives back, and one
  // browser update is enough for that to stop being nothing: then every page after it fails.
  it("never return what a call gives back", () => {
    const loose = Object.entries(sources)
      .filter(([file]) => !file.includes(".test."))
      .flatMap(([file, text]) => [...text.matchAll(/use(?:Layout)?Effect\(\s*\(\)\s*=>\s*(?!\{)([^,\n]*)/g)].map((m) => ({ file, body: m[1].trim() })))
      .filter(({ body }) => /[(.]/.test(body));
    expect(loose).toEqual([]);
  });
});
