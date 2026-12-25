import { C, MONO } from '../ui.js';
import { baseFg, baseBg, tokenStyle } from '../lib/theme.js';

// The `:messages` log — matches `hume-editor/src/editor/message_log.rs`'s
// severity -> scope mapping: a `<sev>.badge` badge next to body text in the bare
// `<sev>`, the scope of `EditorPane`'s gutter signs. The inline diagnostic
// underlines (`diagnostic.<sev>`) are separate.
const ENTRIES = [
  { sev: "error", label: "ERR", text: "failed to load runtime/themes/sand.toml: BadUnderline" },
  { sev: "warning", label: "WARN", text: "lsp server 'rust-analyzer' exited unexpectedly" },
  { sev: "info", label: "INFO", text: "wrote runtime/themes/sand.toml" },
  { sev: "hint", label: "HINT", text: "3 unsaved buffers" },
];

export default function MessagesPane({ theme }) {
  const BG = baseBg(theme);
  const FG = baseFg(theme);

  return (
    <div style={{ borderRadius: 6, overflow: "hidden", border: "1px solid " + C.border, fontFamily: MONO, fontSize: 12, background: BG }}>
      <div style={{ padding: "4px 12px", background: C.bgChrome, color: C.textDimmer, fontSize: 10, borderBottom: "1px solid " + C.border }}>{":messages"}</div>
      {ENTRIES.map(e => (
        <div key={e.sev} style={{ display: "flex", alignItems: "center", gap: 8, padding: "4px 12px" }}>
          <span style={{ ...tokenStyle(e.sev + ".badge", theme, FG, BG, null), borderRadius: 3, padding: "1px 6px", fontSize: 10, fontWeight: 700 }}>
            {e.label}
          </span>
          <span style={tokenStyle(e.sev, theme, FG, BG, null)}>{e.text}</span>
        </div>
      ))}
    </div>
  );
}
