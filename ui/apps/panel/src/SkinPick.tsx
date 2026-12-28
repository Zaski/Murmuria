// The skins: a picture of each one, the owner's own among them, and the text to write a new one.

import { useMemo, useState } from "react";
import { fmt, t, tx } from "./i18n";
import { Icon } from "./icons";
import { scene } from "./scene";
import { allSkins, faint, parseSkin, type Skin, SKINS } from "./skin";

const preview = (s: Skin): React.CSSProperties =>
  ({
    "--scene-a": s.sky[0],
    "--scene-b": s.sky[1],
    "--scene-c": s.sky[2],
    "--scene-x": s.hills[0],
    "--scene-y": s.hills[1],
    "--scene-z": s.hills[2],
    "--scene-bird": s.hills[2],
    "--orb": s.sun,
  }) as React.CSSProperties;

/** A skin in small: its landscape, its name and its main colours. */
function Look({ skin: s, on }: { skin: Skin; on?: boolean }) {
  return (
    <>
      <span className="art" style={preview(s)} dangerouslySetInnerHTML={{ __html: scene("well", s.landscape, 3) }} />
      <span className="skin-name">
        {on && <Icon name="check" size={16} />}
        {s.name}
        <span className="dots" aria-hidden="true">
          {[s.light.frame, s.light.accent, s.live[1], s.light.back].map((c, i) => (
            <i key={i} style={{ background: c }} />
          ))}
        </span>
      </span>
    </>
  );
}

/** A sheet of a skin with its text on it, to read before using it. */
function Sample({ skin: s, mode }: { skin: Skin; mode: "light" | "dark" }) {
  const c = s[mode];
  return (
    <span className="skin-sample" style={{ background: c.back, color: c.ink }}>
      <b>{tx(`theme.${mode}`)}</b>
      <span style={{ background: c.sheet }}>{t("skin.sample")}</span>
    </span>
  );
}

export function SkinPick(props: { value: string; own: unknown; onPick: (id: string) => void; onOwn?: (list: Skin[]) => void }) {
  const all = useMemo(() => allSkins(props.own), [props.own]);
  const mine = all.filter((s) => !SKINS.includes(s));
  const [text, setText] = useState("");
  const [copied, setCopied] = useState("");
  const read = useMemo((): { skin?: Skin; wrong?: string } => {
    if (!text.trim()) return {};
    try {
      const r = parseSkin(JSON.parse(text));
      return "wrong" in r ? { wrong: fmt("skin.wrong", { part: r.wrong }) } : { skin: r.skin };
    } catch {
      return { wrong: t("skin.notJson") };
    }
  }, [text]);
  const weak = read.skin ? faint(read.skin) : [];
  const add = (skin: Skin) => {
    setText("");
    props.onOwn?.([...mine.filter((s) => s.id !== skin.id), skin]);
    props.onPick(skin.id);
  };
  const copy = (s: Skin) => void navigator.clipboard.writeText(JSON.stringify(s, null, 2)).then(() => setCopied(s.id));
  return (
    <div className="skins">
      <div className="skin-grid" role="radiogroup" aria-label={t("settings.ui.skin")}>
        {all.map((s) => (
          <button key={s.id} role="radio" aria-checked={props.value === s.id} className={props.value === s.id ? "on" : ""} onClick={() => props.onPick(s.id)}>
            <Look skin={s} on={props.value === s.id} />
          </button>
        ))}
      </div>
      {props.onOwn && (
        <details className="fold">
          <summary>{t("skin.own")}</summary>
          <p className="hint">{t("skin.ownHint")}</p>
          <textarea rows={8} spellCheck={false} value={text} onChange={(e) => setText(e.target.value)} aria-label={t("skin.own")} />
          {read.wrong && <p className="field-error">{read.wrong}</p>}
          {read.skin && (
            <div className="skin-try">
              <div className="skin-shot">
                <Look skin={read.skin} />
              </div>
              {(["light", "dark"] as const).map((m) => (
                <Sample key={m} skin={read.skin!} mode={m} />
              ))}
              {weak.length > 0 && <p className="field-error">{fmt("skin.faint", { parts: weak.map((k) => tx(`skin.faint.${k}`)).join(", ") })}</p>}
            </div>
          )}
          <div className="actions">
            <button onClick={() => setText(JSON.stringify({ ...SKINS[0], id: "my-skin", name: t("skin.example") }, null, 2))}>{t("skin.start")}</button>
            <button className="primary" disabled={!read.skin} onClick={() => read.skin && add(read.skin)}>
              {t("skin.save")}
            </button>
          </div>
          {mine.map((s) => (
            <div key={s.id} className="row">
              <span className="grow">{s.name}</span>
              <button className="small" onClick={() => copy(s)}>
                {t(copied === s.id ? "skin.copied" : "skin.copy")}
              </button>
              <button className="small" onClick={() => props.onOwn?.(mine.filter((x) => x !== s))}>
                {t("skin.remove")}
              </button>
            </div>
          ))}
        </details>
      )}
    </div>
  );
}
