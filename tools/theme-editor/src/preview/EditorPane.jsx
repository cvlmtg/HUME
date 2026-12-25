import { useState } from 'react';
import { C, MONO, pill } from '../ui.js';
import { fgc, bgc, baseFg, baseBg, fullStyle, cursorColors, diagnosticStyle, tokenStyle } from '../lib/theme.js';
import { BUFFERS, DIFF_SAMPLE, MODES, OVERLAYS, PICKER_ROWS, DRAWER_ROWS, NEIGHBOR_TOP, NEIGHBOR_BOTTOM } from './samples.js';

// Floor under the pane's content height so an overlay (the picker's centered
// panel, the drawer's docked band) always has room to render — the sample
// buffers range from 5 rows (the diff) to ~50, but a terminal pane doesn't
// shrink to fit its content. Not a claim about any real terminal row count.
const PANE_MIN_H = 440;

// One overlay box (completion menu or hover popup) drawn on top of the
// buffer — mirrors `menu_box.rs`'s pairing of a root scope with its
// `.selected`/`.scroll` leaves. The picker and drawer are separate real
// render paths (`picker_panel.rs`, `drawer.rs`) with their own geometry —
// see `PickerPanel`/`DrawerBand` below, not this shared box.
function OverlayBox({ kind, theme }) {
  const boxStyle = (root, selected, scroll) => ({
    bg: bgc(root, theme, baseBg(theme)),
    fg: fgc(root, theme, baseFg(theme)),
    selBg: selected ? bgc(selected, theme, baseBg(theme)) : null,
    selFg: selected ? fgc(selected, theme, baseFg(theme)) : null,
    scroll: fgc(scroll, theme, baseFg(theme)),
  });

  let title, rows, style;
  if (kind === "menu") {
    title = "Completion";
    rows = ["build_default_theme", "bake_if_stale", "background"];
    style = boxStyle("ui.menu", "ui.menu.selected", "ui.menu.scroll");
  } else {
    title = "Hover";
    rows = ["fn bake(&mut self, registry: &ScopeRegistry)", "Pre-resolve every provider scope."];
    style = boxStyle("ui.popup", null, "ui.popup.scroll");
  }

  return (
    <div style={{
      position: "absolute", top: 24, right: 16, width: 220, borderRadius: 6,
      background: style.bg, color: style.fg, boxShadow: "0 6px 20px rgba(0,0,0,0.45)",
      overflow: "hidden", fontSize: 11, zIndex: 2,
    }}>
      <div style={{ padding: "4px 10px", opacity: 0.7, fontSize: 10 }}>{title}</div>
      {rows.map((r, i) => (
        <div key={r} style={{
          padding: "3px 10px",
          background: i === 0 && style.selBg ? style.selBg : "transparent",
          color: i === 0 && style.selFg ? style.selFg : style.fg,
        }}>
          {r}
        </div>
      ))}
      {style.scroll && (
        <div style={{ position: "absolute", top: 4, right: 2, width: 3, height: 24, borderRadius: 2, background: style.scroll }} />
      )}
    </div>
  );
}

// The fuzzy picker — mirrors `panel_geometry` + `draw_picker_panel`
// (`picker_panel.rs`): centered over the pane at `80% x 60%` (clamped to
// 100 cols / 30 rows in the real terminal grid; approximated here as a
// pixel clamp), a square 1-cell border in `ui.text` (no drop shadow — a
// terminal has none), a prompt/query input row with a block cursor and a
// right-aligned `matched/total` counter, and a full-width `ui.text.focus`
// fill on the selected row. Unlike `OverlayBox`'s menu/popup, the picker
// draws no title and no scrollbar thumb — the real panel has neither.
function PickerPanel({ theme }) {
  const bg = baseBg(theme);
  const fg = baseFg(theme);
  const selBg = bgc("ui.text.focus", theme, bg);
  const selFg = fgc("ui.text.focus", theme, fg);
  const cursorBg = bgc("ui.cursor.primary", theme, fg);
  const cursorFg = fgc("ui.cursor.primary", theme, bg);

  return (
    <div style={{
      position: "absolute", inset: 0, display: "flex",
      alignItems: "center", justifyContent: "center", zIndex: 2,
    }}>
      <div style={{
        width: "80%", maxWidth: 780, height: "60%", maxHeight: 600,
        background: bg, color: fg, border: "1px solid " + fg,
        display: "flex", flexDirection: "column", overflow: "hidden", fontSize: 13,
      }}>
        <div style={{ display: "flex", alignItems: "center", padding: "0 6px", minHeight: 20 }}>
          <span>{"> theme"}</span>
          <span style={{ background: cursorBg, color: cursorFg }}>{" "}</span>
          <span style={{ flex: 1 }} />
          <span>{"12/340"}</span>
        </div>
        {PICKER_ROWS.map((r, i) => (
          <div key={r} style={{
            padding: "0 6px", minHeight: 20,
            background: i === 0 ? selBg : "transparent",
            color: i === 0 ? selFg : fg,
          }}>
            {r}
          </div>
        ))}
      </div>
    </div>
  );
}

// The drawer — mirrors `DrawerWidget::render` (`drawer.rs`): a full-width
// band docked directly above the statusline (rendered here as the pane's
// last flex child, so it shrinks the buffer area above it rather than
// floating over it), filled `ui.menu` with no border and no title, a
// blank row 0 (the real drawer's only separation from the pane above), and
// a full-width `ui.menu.selected` fill on the selected row.
function DrawerBand({ theme }) {
  const bg = bgc("ui.menu", theme, baseBg(theme));
  const fg = fgc("ui.menu", theme, baseFg(theme));
  const selBg = bgc("ui.menu.selected", theme, bg);
  const selFg = fgc("ui.menu.selected", theme, fg);

  return (
    <div style={{ background: bg, color: fg, fontSize: 13, flexShrink: 0 }}>
      <div style={{ minHeight: 20 }} />
      {DRAWER_ROWS.map((r, i) => (
        <div key={r} style={{
          padding: "0 12px", minHeight: 20, whiteSpace: "pre",
          background: i === 0 ? selBg : "transparent",
          color: i === 0 ? selFg : fg,
        }}>
          {r}
        </div>
      ))}
    </div>
  );
}

// Render one `[text, scope, tag?]` token, handling the one tag shape
// `tokenStyle` can't express on its own: a bar-cursor head with no theme
// entry for its chain, where the real terminal cursor would show through.
// Approximated with a thin foreground-colored caret rather than a filled
// cell. Shared by the plain-buffer lines and `DiffRows` so the two don't
// drift on how a head/selection tag turns into a rendered span.
function renderToken(tok, i, tag, theme, fallbackFg, editorBg) {
  if (tag?.bar) {
    return (
      <span key={i}>
        <span style={{ borderLeft: "2px solid " + tag.fg }} />
        <span style={tokenStyle(tok[1], theme, fallbackFg, editorBg, null)}>{tok[0]}</span>
      </span>
    );
  }
  return <span key={i} style={tokenStyle(tok[1], theme, fallbackFg, editorBg, tag)}>{tok[0]}</span>;
}

// The diff buffer: a git-diff-shaped view. Each changed row gets a full-row
// `.line`-suffixed background (HUME's own addition) and a sign-column glyph
// from the matching bare scope (Helix's own gutter-marker name); the row's
// own word-level change is a nested `diff.plus.word`/`.minus.word` span —
// same layering as `runtime/plugins/core/git-diff/lib/render.scm`.
function DiffRows({ theme, BG, FG, lnr, gutterBg, tagStyle }) {
  return DIFF_SAMPLE.rows.map(row => {
    const rowBg = row.rowScope ? bgc(row.rowScope, theme, BG) : BG;
    const rowFg = row.rowScope ? fgc(row.rowScope, theme, FG) : FG;
    return (
      <div key={row.n} style={{ display: "flex", background: rowBg, minHeight: 20 }}>
        <span style={{ width: 16, textAlign: "center", color: row.sign ? fgc(row.sign.scope, theme, rowFg) : "transparent", background: gutterBg, flexShrink: 0, fontSize: 12 }}>
          {row.sign ? row.sign.glyph : "·"}
        </span>
        <span style={{ display: "inline-block", width: 32, textAlign: "right", paddingRight: 12, color: lnr, background: gutterBg, userSelect: "none", flexShrink: 0, fontSize: 12 }}>{row.n}</span>
        <span style={{ whiteSpace: "pre", color: rowFg }}>
          {row.t.map((tok, i) => renderToken(tok, i, tagStyle(tok[2]), theme, rowFg, rowBg))}
        </span>
      </div>
    );
  });
}

// One pane in the neighbor column — its own line-number gutter (gutters are
// per-pane, hume-engine/src/pane.rs) and a few syntax-highlighted lines.
// Dimmed via CSS opacity: a 0.5 lerp of fg/bg toward `ui.background`
// (`PANE_DIM_FACTOR`, hume-engine/src/pipeline/mod.rs:200-202) is exactly
// what 50% opacity over an `ui.background`-filled ancestor already produces.
// Every unfocused pane is forced to Normal mode regardless of the mode
// buttons above (hume-editor/src/editor/frame.rs:64-68), so its head always
// takes the plain block-cursor chain, never the active mode's.
function NeighborPane({ lines, theme, BG, FG, lnr, gutterBg, gutterSelBg, virtualFg }) {
  const headStyle = cursorColors("normal", true, theme);
  return (
    <div style={{ flex: 1, minHeight: 0, opacity: 0.5, overflow: "hidden", padding: "4px 0" }}>
      {lines.map(line => (
        <div key={line.n} style={{ display: "flex", padding: "0 8px", minHeight: 20 }}>
          <span style={{ display: "inline-block", width: 18, textAlign: "right", paddingRight: 8, color: lnr, background: line.t.some(tok => tok[2] === "head") ? gutterSelBg : gutterBg, userSelect: "none", flexShrink: 0, fontSize: 12 }}>{line.n}</span>
          <span style={{ whiteSpace: "pre" }}>
            {line.t.map((tok, i) => (
              <span key={i} style={tokenStyle(tok[1], theme, FG, BG, tok[2] === "head" ? headStyle : null)}>{tok[0]}</span>
            ))}
          </span>
        </div>
      ))}
      <div style={{ padding: "0 8px", color: virtualFg }}>{"~"}</div>
    </div>
  );
}

// The seam between the focused pane and the neighbor column — one character
// wide, a `│` run rather than a filled bar (`draw_box_border`'s vertical
// edge is exactly this: one glyph per row). In a plain two/three-pane split
// the seam is adjacent to the focused pane along its whole height, so it's
// `ui.window.focused` top to bottom; the `├` marks where the neighbor
// column's own horizontal seam (below) meets it.
function VSeam({ fg, bg }) {
  const half = Array.from({ length: 11 });
  return (
    <div style={{ width: "1ch", flexShrink: 0, display: "flex", flexDirection: "column", background: bg, color: fg, fontSize: 13, lineHeight: "20px", overflow: "hidden" }}>
      <div style={{ flex: 1, overflow: "hidden" }}>
        {half.map((_, i) => <div key={i}>{"│"}</div>)}
      </div>
      <div>{"├"}</div>
      <div style={{ flex: 1, overflow: "hidden" }}>
        {half.map((_, i) => <div key={i}>{"│"}</div>)}
      </div>
    </div>
  );
}

// The seam between the two stacked neighbor panes — a `─` run in `ui.window`
// (muted), not `ui.window.focused`: it isn't adjacent to the focused pane,
// so `focused_seam_segment` (hume-engine/src/pipeline/seams.rs)
// never lights it up. This is the only place in the preview `ui.window`
// (as opposed to `ui.window.focused`) is actually demonstrated.
function HSeam({ fg, bg }) {
  return (
    <div style={{ minHeight: 20, background: bg, color: fg, whiteSpace: "pre", overflow: "hidden" }}>
      {"─".repeat(60)}
    </div>
  );
}

export default function EditorPane({ theme }) {
  const [bufIdx, setBufIdx] = useState(0);
  const [modeIdx, setModeIdx] = useState(0);
  const [overlay, setOverlay] = useState("none");
  const mode = MODES[modeIdx];
  const buf = BUFFERS[bufIdx];
  const isDiff = buf === DIFF_SAMPLE;

  const BG = baseBg(theme);
  // Every chrome fallback below is `FG`, not a hex of its own: `resolve_raw`
  // (hume-engine/src/theme/mod.rs) falls back to `Theme::default`, which the
  // loader folds `ui.text` into. A literal here previews a colour HUME would
  // never render for a theme that leaves the scope unset.
  const FG = baseFg(theme);
  const lnr = fgc("ui.linenr", theme, FG);
  const lnrS = fgc("ui.linenr.selected", theme, FG);
  // Under the gutter's own cells and over the cursorline, on text rows only.
  const gutterBg = bgc("ui.gutter", theme, "transparent");
  const gutterSelBg = bgc("ui.gutter.selected", theme, "transparent");
  const rowFg = fgc(mode.scope, theme, fgc("ui.statusline", theme, FG));
  const rowBg = bgc(mode.scope, theme, bgc("ui.statusline", theme, BG));
  // No dotted-chain fallback here, unlike every other scope on this row:
  // `EditorColors::from_theme` (hume-editor/src/ui/theme.rs) tests for an
  // explicit entry and otherwise reuses the row's own mode-tinted style,
  // precisely so an absent separator doesn't resolve to the untinted base
  // `ui.statusline` and punch a hole of the wrong colour through a tinted row.
  const sepFg = theme.scope("ui.statusline.separator") !== undefined
    ? fgc("ui.statusline.separator", theme, rowFg)
    : rowFg;
  const brdFocused = fgc("ui.window.focused", theme, FG);
  const brd = fgc("ui.window", theme, FG);
  const statusBg = rowBg !== "transparent" ? rowBg : BG;

  // `isCur` below only ever matches when `buf.cursorLine` names a real line,
  // so no separate guard is needed here for buffers that omit it.
  const cursorlineBg = bgc("ui.cursorline.primary", theme, "transparent");
  const indentGuideFg = fgc("ui.virtual.indent-guide", theme, FG);
  const whitespaceFg = fgc("ui.virtual.whitespace", theme, FG);
  const virtualFg = fgc("ui.virtual", theme, FG);
  // `ui.popup` is not on `ui.context`'s dot chain, so the fallback is explicit
  // (`compute_ui`, hume-engine/src/theme/mod.rs).
  const contextBg = theme.scope("ui.context") !== undefined
    ? bgc("ui.context", theme, BG)
    : bgc("ui.popup", theme, BG);

  // Returns the tagged scope's own style (fg/bg/mods), or null for "nothing
  // to layer" — `tokenStyle`'s `tag?.fg ?? s?.fg ?? fallbackFg` already
  // resolves that exactly like `ResolvedStyle::layer` does: an unset field
  // inherits what's underneath rather than being overridden.
  // `d` (the current line's own diagnostic, when it has one) is only ever
  // needed for the "diag" tag — every other caller omits it.
  function tagStyle(tag, d) {
    if (!tag) return null;
    if (tag === "cursor" || tag === "cursor2") {
      const primary = tag === "cursor";
      // `barPrimary` (Insert only, HUME's default `insert-cursor-shape`) means
      // the primary head has no configured Block shape: the real terminal bar
      // is the sole indicator, so nothing from the theme is layered over it.
      // With HUME's default `bar` shape a secondary head goes unpainted too
      // (see `cursor_is_block` in hume-engine/src/style/mod.rs) — but this
      // preview always paints "cursor2" regardless, deliberately showing the
      // `insert-cursor-shape = block` case so `ui.cursor.insert` stays
      // editable and visible here.
      if (primary && mode.barPrimary) {
        return { fg: FG, bg: null, bar: true };
      }
      return cursorColors(mode.chain, primary, theme);
    }
    if (tag === "sel") return fullStyle("ui.selection.primary", theme);
    if (tag === "sel2") return fullStyle("ui.selection", theme);
    if (tag === "match") return fullStyle("ui.cursor.match", theme);
    if (tag === "search") return fullStyle("ui.cursor.match.search", theme);
    if (tag === "diag") return d ? diagnosticStyle(d.sev, theme) : null;
    return null;
  }

  const diag = buf.diagnostics ?? [];

  return (
    <div style={{ background: BG, borderRadius: 8, overflow: "hidden", border: "1px solid " + C.border, fontFamily: MONO, fontSize: 13, lineHeight: "20px", boxShadow: "0 8px 32px rgba(0,0,0,0.4)" }}>
      <div style={{ display: "flex", alignItems: "center", padding: "6px 14px", borderBottom: "1px solid " + C.border, background: C.bgChrome, gap: 8 }}>
        <div style={{ display: "flex", gap: 6 }}>
          <span style={{ width: 10, height: 10, borderRadius: "50%", background: "#ff5f56" }} />
          <span style={{ width: 10, height: 10, borderRadius: "50%", background: "#ffbd2e" }} />
          <span style={{ width: 10, height: 10, borderRadius: "50%", background: "#27c93f" }} />
        </div>
        <span style={{ color: C.textDimmer, fontSize: 11 }}>{buf.name}</span>
      </div>

      {/* PANE_MIN_H floors this column, not the pane root, so the drawer
          band below can shrink it (as `EngineView::pane_area` shrinks the
          real viewport) instead of growing the frame. */}
      <div style={{ minHeight: PANE_MIN_H, display: "flex", flexDirection: "column" }}>
        <div style={{ flex: 1, minHeight: 0, display: "flex", position: "relative" }}>
          <div style={{ flex: 1, padding: "4px 0", overflowX: "auto", overflowY: "hidden", position: "relative" }}>
            {(overlay === "menu" || overlay === "popup") && <OverlayBox kind={overlay} theme={theme} />}
            {overlay === "picker" && <PickerPanel theme={theme} />}

            {isDiff ? (
              <DiffRows theme={theme} BG={BG} FG={FG} lnr={lnr} gutterBg={gutterBg} tagStyle={tagStyle} />
            ) : (
              <>
                {/* Scope header rows: the sticky lines' own number and tokens over
                    ui.context, with no cursorline tint and no selection or cursor. */}
                {(buf.sticky ?? []).map(n => {
                  const line = buf.lines.find(l => l.n === n);
                  return (
                    <div key={"ctx" + n} style={{ display: "flex", padding: "0 12px 0 0", background: contextBg, minHeight: 20 }}>
                      <span style={{ width: 16, flexShrink: 0 }} />
                      <span style={{ display: "inline-block", width: 36, textAlign: "right", paddingRight: 12, color: lnr, userSelect: "none", flexShrink: 0, fontSize: 12 }}>{line.n}</span>
                      <span style={{ whiteSpace: "pre" }}>
                        {line.t.map((tok, i) => renderToken(tok, i, null, theme, FG, contextBg))}
                      </span>
                    </div>
                  );
                })}
                {buf.lines.map(line => {
                  const isCur = line.n === buf.cursorLine;
                  const d = diag.find(x => x.line === line.n);
                  const lineBg = line.rowScope ? bgc(line.rowScope, theme, "transparent") : "transparent";
                  return (
                    <div key={line.n} style={{ display: "flex", padding: "0 12px 0 0", background: isCur ? cursorlineBg : lineBg, minHeight: 20 }}>
                      <span style={{ width: 16, textAlign: "center", color: d ? fgc(d.sev, theme, FG) : "transparent", background: isCur ? gutterSelBg : gutterBg, flexShrink: 0, fontSize: 12 }}>
                        {d ? "●" : ""}
                      </span>
                      <span style={{ display: "inline-block", width: 36, textAlign: "right", paddingRight: 12, color: isCur ? lnrS : lnr, background: isCur ? gutterSelBg : gutterBg, userSelect: "none", flexShrink: 0, fontSize: 12 }}>{line.n}</span>
                      <span style={{ whiteSpace: "pre" }}>
                        {line.t.length === 0 && <span>{" "}</span>}
                        {line.t.map((tok, i) => renderToken(tok, i, tagStyle(tok[2], d), theme, FG, line.rowScope ? bgc(line.rowScope, theme, BG) : BG))}
                      </span>
                      {d && (
                        <span style={{ marginLeft: 12, whiteSpace: "pre", ...tokenStyle(d.sev + ".diagnostic.inline", theme, FG, BG, null) }}>
                          {"■ " + d.msg}
                        </span>
                      )}
                    </div>
                  );
                })}
                {/* ui.virtual: end-of-buffer filler rows, Helix's tilde convention. */}
                {[0, 1].map(i => (
                  <div key={"eob" + i} style={{ padding: "0 12px", color: virtualFg }}>{"~"}</div>
                ))}
                {/* ui.virtual.indent-guide / ui.virtual.whitespace: the indicators
                    shown when indent-guides / whitespace rendering are on. */}
                <div style={{ padding: "0 12px", display: "flex", gap: 18, fontSize: 11 }}>
                  <span style={{ color: C.textDim }}>{"indent "}<span style={{ color: indentGuideFg }}>{"│ │ │"}</span></span>
                  <span style={{ color: C.textDim }}>{"space "}<span style={{ color: whitespaceFg }}>{"· · ·"}</span></span>
                </div>
              </>
            )}
          </div>

          <VSeam fg={brdFocused} bg={BG} />
          <div style={{ width: 200, flexShrink: 0, display: "flex", flexDirection: "column" }}>
            <NeighborPane lines={NEIGHBOR_TOP} theme={theme} BG={BG} FG={FG} lnr={lnr} gutterBg={gutterBg} gutterSelBg={gutterSelBg} virtualFg={virtualFg} />
            <HSeam fg={brd} bg={BG} />
            <NeighborPane lines={NEIGHBOR_BOTTOM} theme={theme} BG={BG} FG={FG} lnr={lnr} gutterBg={gutterBg} gutterSelBg={gutterSelBg} virtualFg={virtualFg} />
          </div>
        </div>
        {overlay === "drawer" && <DrawerBand theme={theme} />}
      </div>

      <div style={{ display: "flex", alignItems: "center", background: statusBg, borderTop: "1px solid " + brd, fontSize: 11, fontFamily: MONO }}>
        <span style={{ padding: "3px 10px", color: rowFg }}>{(buf.cursorLine ?? 1) + ":1 " + buf.name + " [+]"}</span>
        <span style={{ flex: 1 }} />
        <span style={{ padding: "3px 10px", color: sepFg }}>{"│"}</span>
        <span style={{ padding: "3px 10px", color: rowFg, fontWeight: 700 }}>{mode.label}</span>
      </div>

      <div style={{ display: "flex", gap: 4, padding: "6px 10px", background: C.bgChrome, borderTop: "1px solid " + C.border, flexWrap: "wrap" }}>
        {BUFFERS.map((b, i) => (
          <button key={b.name} onClick={() => setBufIdx(i)} style={pill(i === bufIdx)}>
            {b.name}
          </button>
        ))}
      </div>
      <div style={{ display: "flex", gap: 4, padding: "0 10px 6px", background: C.bgChrome, flexWrap: "wrap" }}>
        {MODES.map((m, i) => (
          <button key={m.scope} onClick={() => setModeIdx(i)} style={pill(i === modeIdx)}
            title={"Preview " + m.scope}
          >
            {m.label}
          </button>
        ))}
        <span style={{ width: 1, background: C.border, margin: "2px 4px" }} />
        {OVERLAYS.map(o => (
          <button key={o.key} onClick={() => setOverlay(o.key)} style={pill(overlay === o.key, { activeBg: C.brand })}>
            {o.label}
          </button>
        ))}
      </div>
    </div>
  );
}
