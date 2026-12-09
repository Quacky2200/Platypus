// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Localization: a title screen in four languages. The strings are a JSON table
// (`Localization.load`), the buttons switch `Localization.locale`, and the screen redraws when
// `onChanged` says the language changed. The greeting fills a `{name}` placeholder, the coin line
// picks its plural form (`Localization.plural`: French has a "none" form here, English doesn't),
// "Credits" is missing in German and falls back to English, and Japanese asks for its own font
// (`Localization.setFont`). A number, a percentage and today's date are written each language's
// way (`formatNumber`, `formatPercent`, `formatDate`, `formatTime`). L cycles the languages too.

import "./main.css";

const STRINGS = `{
  "en": { "title": "Fox Run", "start": "Start", "options": "Options", "credits": "Credits", "quit": "Quit",
          "hello": "Welcome back, {name}!", "coins.one": "{0} coin", "coins.other": "{0} coins", "language": "Language" },
  "fr": { "title": "La Course du Renard", "start": "Commencer", "options": "Options", "credits": "Crédits", "quit": "Quitter",
          "hello": "Bon retour, {name} !", "coins.zero": "aucune pièce", "coins.one": "{0} pièce", "coins.other": "{0} pièces", "language": "Langue" },
  "de": { "title": "Fuchslauf", "start": "Starten", "options": "Optionen", "quit": "Beenden",
          "hello": "Willkommen zurück, {name}!", "coins.one": "{0} Münze", "coins.other": "{0} Münzen", "language": "Sprache" },
  "ja": { "title": "キツネラン", "start": "スタート", "options": "オプション", "credits": "クレジット", "quit": "終了",
          "hello": "おかえりなさい、{name}さん！", "coins.one": "コイン{0}枚", "coins.other": "コイン{0}枚", "language": "言語" }
}`;

const LANGS = ["en", "fr", "de", "ja"];
const NAMES = ["English", "Français", "Deutsch", "日本語"];

Localization.load(STRINGS);
Localization.setFont("ja", "Yu Gothic UI");
Localization.locale = "en";

const t = (key: string) => Localization.get(key);

function Menu() {
  const [, setTick] = useState(0);
  const [coins, setCoins] = useState(0);
  // Redraw when the language changes (the subscription returns the function that stops it).
  useEffect(() => Localization.onChanged(() => setTick((n) => n + 1)), []);
  const font = Localization.font;
  // The language's own font, or the default one ("" falls back to it).
  const text = (size: number, color: string) => ({ fontSize: size, color, fontFamily: font !== "" ? font : "Inter" });
  return (
    <box style={{ width: "100%", height: "100%", backgroundColor: "#1d2433", alignItems: "center", justifyContent: "center", flexDirection: "column", gap: 14 }}>
      <text style={{ ...text(42, "#f2cc8f"), fontWeight: 700 }}>{t("title")}</text>
      <text style={text(16, "#c8d4e4")}>{Localization.format("hello", ["name=Ada"])}</text>
      <box style={{ flexDirection: "row", gap: 10, alignItems: "center" }}>
        <box className="btn" onClick={() => setCoins(Math.max(0, coins - 1))}>
          <text style={text(16, "#ffffff")}>-</text>
        </box>
        <text style={{ ...text(18, "#f0c674"), minWidth: 160, textAlign: "center" }}>{Localization.plural("coins", coins)}</text>
        <box className="btn" onClick={() => setCoins(coins + 1)}>
          <text style={text(16, "#ffffff")}>+</text>
        </box>
      </box>
      <text style={text(14, "#a3b8cc")}>
        {`${Localization.formatNumber(1234567.5, 2)} · ${Localization.formatPercent(0.25)} · ${Localization.formatDate(DateTime.now, "long")} ${Localization.formatTime(DateTime.now)}`}
      </text>
      {["start", "options", "credits", "quit"].map((k) => (
        <box key={k} className="btn wide">
          <text style={text(18, "#ffffff")}>{t(k)}</text>
        </box>
      ))}
      <text style={text(13, "#8f9bb0")}>{`${t("language")}: ${Localization.locale}`}</text>
      <box style={{ flexDirection: "row", gap: 8 }}>
        {LANGS.map((l, i) => (
          <box key={l} className={Localization.locale === l ? "btn on" : "btn"} onClick={() => (Localization.locale = l)}>
            <text style={{ fontSize: 14, color: "#ffffff", fontFamily: l === "ja" ? "Yu Gothic UI" : "Inter" }}>{NAMES[i]}</text>
          </box>
        ))}
      </box>
    </box>
  );
}

class Keys extends Component {
  override onUpdate() {
    if (input.getKeyDown("KeyL")) {
      const i = LANGS.indexOf(Localization.locale);
      Localization.locale = LANGS[(i + 1) % LANGS.length];
    }
  }
}

register({ Keys });
createRoot().render(<Menu />);
