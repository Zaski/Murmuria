// Reports for the owner can be written as HTML: headings, cards, tables, diagrams drawn in SVG, arrows. They are
// shown in a sandboxed frame: no script runs and nothing is loaded from outside, so a report can only be looked at.
// The frame wears the panel's theme, light or dark, and grows to fit its content.
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { Prose } from "./prose";

/** Whether a text is an HTML report rather than plain text with light formatting. */
export function isHtml(text: string): boolean {
  return /^\s*<(!doctype|html|style|article|section|div|header|main|h[1-6]|p|figure|svg|table|ul|ol)\b/i.test(text);
}

/** Plain text and light formatting as prose; an HTML report in its frame. */
export function Rich({ text, title }: { text: string; title?: string }) {
  return isHtml(text) ? <HtmlFrame html={text} title={title ?? ""} /> : <Prose text={text} />;
}

const VARS = [
  "--bg", "--surface", "--surface-2", "--surface-3", "--text", "--text-2", "--text-3", "--border", "--border-strong",
  "--accent", "--accent-soft", "--accent-text", "--on-accent", "--ok", "--ok-soft", "--warn", "--warn-soft", "--bad",
  "--bad-soft", "--info", "--info-soft", "--busy", "--busy-soft", "--font", "--font-display", "--mono", "--r", "--r-sm",
  "--r-lg", "--shadow-1",
];

/** What a report can use: the theme's colours as variables and a few ready-made pieces (card, grid, pill, callout, flow). */
const BASE = `
html { color-scheme: inherit; }
*, *::before, *::after { box-sizing: border-box; }
img { max-width: 100%; }
body { margin: 0; display: flow-root; font: 15px/1.55 var(--font); color: var(--text); background: transparent; overflow-wrap: anywhere; }
h1, h2, h3, h4 { font-family: var(--font-display); line-height: 1.25; margin: 1.1em 0 0.45em; text-wrap: balance; }
h1 { font-size: 1.45rem; } h2 { font-size: 1.2rem; } h3 { font-size: 1.02rem; } h4 { font-size: 0.92rem; color: var(--text-2); }
body > :first-child { margin-top: 0; }
p { margin: 0.5em 0; max-width: 80ch; text-wrap: pretty; }
ul, ol { padding-left: 1.3rem; margin: 0.45em 0; } li { margin: 0.2em 0; }
a { color: var(--accent-text); }
strong { font-weight: 650; }
code { font-family: var(--mono); font-size: 0.88em; background: var(--surface-2); padding: 0.1em 0.35em; border-radius: 5px; }
table { border-collapse: collapse; width: 100%; margin: 0.6em 0; font-size: 0.92em; }
th, td { text-align: left; padding: 0.45em 0.6em; border-bottom: 1px solid var(--border); vertical-align: top; }
th { color: var(--text-2); font-weight: 600; }
figure { margin: 0.8em 0; } figcaption { color: var(--text-3); font-size: 0.85em; margin-top: 0.3em; }
svg { max-width: 100%; height: auto; }
svg text { fill: currentColor; font-family: var(--font); }
hr { border: 0; border-top: 1px solid var(--border); margin: 1.2em 0; }
.muted { color: var(--text-2); } .faint { color: var(--text-3); }
.grid { display: grid; gap: 0.8rem; grid-template-columns: repeat(auto-fit, minmax(min(100%, 240px), 1fr)); margin: 0.8em 0; }
.card { background: var(--surface-2); border-radius: var(--r); padding: 0.85rem 1rem; }
.card .card, .card pre { background: var(--surface); }
.card > :first-child { margin-top: 0; } .card > :last-child { margin-bottom: 0; }
.card.recommended { box-shadow: inset 0 0 0 2px var(--accent); }
.pill { display: inline-block; white-space: nowrap; padding: 0.1em 0.6em; border-radius: 999px; font-size: 0.82em; background: var(--surface-2); color: var(--text-2); }
.pill.ok { background: var(--ok-soft); color: var(--ok); } .pill.warn { background: var(--warn-soft); color: var(--warn); }
.pill.bad { background: var(--bad-soft); color: var(--bad); } .pill.info { background: var(--info-soft); color: var(--info); }
.pill.accent { background: var(--accent-soft); color: var(--accent-text); }
.callout { border-radius: var(--r); padding: 0.75rem 1rem; background: var(--info-soft); margin: 0.8em 0; }
.callout.warn { background: var(--warn-soft); } .callout.ok { background: var(--ok-soft); }
.flow { display: flex; flex-wrap: wrap; align-items: center; gap: 0.5rem; margin: 0.8em 0; }
.flow > * { background: var(--surface-2); border-radius: var(--r-sm); padding: 0.4rem 0.7rem; }
.flow > .arrow { border: 0; background: none; padding: 0; color: var(--text-3); }
@media (min-width: 721px) {
  /* The arrow goes with the step it leads to, so that no line ends in one. */
  .flow > .arrow { display: none; }
  .flow > .arrow + * { position: relative; margin-left: 1.3rem; }
  .flow > .arrow + *::before { content: "→"; position: absolute; left: -1.45rem; color: var(--text-3); }
}
@media (max-width: 720px) {
  .flow { flex-direction: column; align-items: stretch; }
  .flow > .arrow { align-self: center; rotate: 90deg; }
}
.pros li::marker { content: "+  "; color: var(--ok); } .cons li::marker { content: "−  "; color: var(--bad); }
`;

function frameDoc(html: string, inside: Element): string {
  // The colours of the block the report is in: a card in it is a tone up from there, not from the page.
  const around = getComputedStyle(inside);
  const vars = VARS.map((v) => `${v}: ${around.getPropertyValue(v)};`).join(" ");
  const scheme = around.colorScheme || "light dark";
  return `<!doctype html><html><head><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:">
<base target="_blank"><style>:root { ${vars} color-scheme: ${scheme}; } ${BASE}</style></head><body>${html}</body></html>`;
}

/** Changes whenever the panel's theme does: a light or dark choice, or the system's when the panel follows it. */
function useThemeKey(): string {
  const read = () => `${document.documentElement.dataset.theme ?? "system"}-${matchMedia("(prefers-color-scheme: dark)").matches}`;
  const [key, setKey] = useState(read);
  useEffect(() => {
    const update = () => setKey(read());
    const watch = new MutationObserver(update);
    watch.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
    const media = matchMedia("(prefers-color-scheme: dark)");
    media.addEventListener("change", update);
    return () => {
      watch.disconnect();
      media.removeEventListener("change", update);
    };
  }, []);
  return key;
}

function HtmlFrame({ html, title }: { html: string; title: string }) {
  const frame = useRef<HTMLIFrameElement>(null);
  const [height, setHeight] = useState(160);
  const theme = useThemeKey();
  const [doc, setDoc] = useState("");
  useLayoutEffect(() => {
    if (frame.current?.parentElement) setDoc(frameDoc(html, frame.current.parentElement));
  }, [html, theme]);
  useEffect(() => {
    const f = frame.current;
    if (!f) return;
    let watch: ResizeObserver | undefined;
    const fit = () => {
      const body = f.contentDocument?.body;
      if (body) setHeight(Math.ceil(body.getBoundingClientRect().height) + 4);
    };
    const loaded = () => {
      fit();
      const body = f.contentDocument?.body;
      if (body) {
        watch = new ResizeObserver(fit);
        watch.observe(body);
      }
    };
    f.addEventListener("load", loaded);
    return () => {
      f.removeEventListener("load", loaded);
      watch?.disconnect();
    };
  }, [doc]);
  return (
    <iframe
      ref={frame}
      className="rich-frame"
      title={title}
      // No scripts: same origin only lets the panel measure the report's height.
      // A link with target="_top" opens a page of the panel itself, on the owner's click.
      sandbox="allow-same-origin allow-popups allow-popups-to-escape-sandbox allow-top-navigation-by-user-activation"
      srcDoc={doc}
      style={{ height }}
    />
  );
}
