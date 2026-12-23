import { Fragment, type ReactNode } from "react";

/**
 * A small, safe subset of Markdown for documentation and reports: headings (#, ##, ###), bullet and numbered
 * lists, paragraphs, **bold**, `code` and > quotes. No HTML passes through: everything becomes React text.
 */
export type Block =
  | { kind: "h"; level: 1 | 2 | 3; text: string }
  | { kind: "p"; text: string }
  | { kind: "quote"; text: string }
  | { kind: "ul" | "ol"; items: string[] };

export function blocks(source: string): Block[] {
  const out: Block[] = [];
  let para: string[] = [];
  const flush = () => {
    if (para.length) out.push({ kind: "p", text: para.join(" ") });
    para = [];
  };
  for (const raw of source.replace(/\r\n/g, "\n").split("\n")) {
    const line = raw.trimEnd();
    const h = /^(#{1,3})\s+(.*)$/.exec(line);
    const ul = /^\s*[-*•]\s+(.*)$/.exec(line);
    const ol = /^\s*\d+[.)]\s+(.*)$/.exec(line);
    const q = /^>\s?(.*)$/.exec(line);
    if (!line.trim()) flush();
    else if (h) {
      flush();
      out.push({ kind: "h", level: h[1].length as 1 | 2 | 3, text: h[2] });
    } else if (ul || ol) {
      flush();
      const kind = ul ? "ul" : "ol";
      const text = (ul ?? ol)![1];
      const last = out.at(-1);
      if (last && last.kind === kind) last.items.push(text);
      else out.push({ kind, items: [text] });
    } else if (q) {
      flush();
      const last = out.at(-1);
      if (last?.kind === "quote") last.text += ` ${q[1]}`;
      else out.push({ kind: "quote", text: q[1] });
    } else {
      // A line that follows a list item without a blank line continues it.
      const last = out.at(-1);
      if (!para.length && last && (last.kind === "ul" || last.kind === "ol") && /^\s{2,}/.test(raw)) {
        last.items[last.items.length - 1] += ` ${line.trim()}`;
      } else para.push(line.trim());
    }
  }
  flush();
  return out;
}

/** **bold** and `code` inside a line. */
export function inline(text: string): ReactNode[] {
  const out: ReactNode[] = [];
  const re = /\*\*([^*]+)\*\*|`([^`]+)`/g;
  let at = 0;
  let m: RegExpExecArray | null;
  while ((m = re.exec(text))) {
    if (m.index > at) out.push(text.slice(at, m.index));
    out.push(m[1] !== undefined ? <strong key={m.index}>{m[1]}</strong> : <code key={m.index}>{m[2]}</code>);
    at = m.index + m[0].length;
  }
  if (at < text.length) out.push(text.slice(at));
  return out;
}

export function Prose({ text }: { text: string }) {
  return (
    <div className="prose">
      {blocks(text).map((b, i) => {
        if (b.kind === "h") {
          const H = (["h3", "h4", "h5"] as const)[b.level - 1];
          return <H key={i}>{inline(b.text)}</H>;
        }
        if (b.kind === "p") return <p key={i}>{inline(b.text)}</p>;
        if (b.kind === "quote") return <blockquote key={i}>{inline(b.text)}</blockquote>;
        const L = b.kind;
        return (
          <L key={i}>
            {b.items.map((x, j) => (
              <li key={j}>
                <Fragment>{inline(x)}</Fragment>
              </li>
            ))}
          </L>
        );
      })}
    </div>
  );
}
