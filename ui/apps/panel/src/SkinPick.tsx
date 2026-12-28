// The skins: a picture of each one, the owner's own among them, and the text to write a new one.

import { useMemo, useState } from "react";
import { fmt, t } from "./i18n";
import { Icon } from "./icons";
import { scene } from "./scene";
import { allSkins, parseSkin, type Skin, SKINS } from "./skin";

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

export function SkinPick(props: { value: string; own: unknown; onPick: (id: string) => void; onOwn?: (list: Skin[]) => void }) {
  const all = useMemo(() => allSkins(props.own), [props.own]);
  const mine = all.filter((s) => !SKINS.includes(s));
  const [text, setText] = useState("");
  const [wrong, setWrong] = useState("");
  const add = () => {
    let x: unknown;
    try {
      x = JSON.parse(text);
    } catch {
      return setWrong(t("skin.notJson"));
    }
    const r = parseSkin(x);
    if ("wrong" in r) return setWrong(fmt("skin.wrong", { part: r.wrong }));
    setWrong("");
    setText("");
    props.onOwn?.([...mine.filter((s) => s.id !== r.skin.id), r.skin]);
    props.onPick(r.skin.id);
  };
  return (
    <div className="skins">
      <div className="skin-grid" role="radiogroup" aria-label={t("settings.ui.skin")}>
        {all.map((s) => (
          <button key={s.id} role="radio" aria-checked={props.value === s.id} className={props.value === s.id ? "on" : ""} onClick={() => props.onPick(s.id)}>
            <span className="art" style={preview(s)} dangerouslySetInnerHTML={{ __html: scene("well", s.landscape, 3) }} />
            <span className="skin-name">
              {props.value === s.id && <Icon name="check" size={16} />}
              {s.name}
              <span className="dots" aria-hidden="true">
                {[s.light.frame, s.light.accent, s.live[1], s.light.back].map((c) => (
                  <i key={c} style={{ background: c }} />
                ))}
              </span>
            </span>
          </button>
        ))}
      </div>
      {props.onOwn && (
        <details className="fold">
          <summary>{t("skin.own")}</summary>
          <p className="hint">{t("skin.ownHint")}</p>
          <textarea rows={8} spellCheck={false} value={text} onChange={(e) => setText(e.target.value)} aria-label={t("skin.own")} />
          {wrong && <p className="field-error">{wrong}</p>}
          <div className="actions">
            <button onClick={() => setText(JSON.stringify({ ...SKINS[0], id: "my-skin", name: t("skin.example") }, null, 2))}>{t("skin.start")}</button>
            <button className="primary" disabled={!text.trim()} onClick={add}>
              {t("skin.save")}
            </button>
          </div>
          {mine.map((s) => (
            <div key={s.id} className="row">
              <span className="grow">{s.name}</span>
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
