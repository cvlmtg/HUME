// The scope catalog tracks what HUME resolves by fixed name. UI, Cursor,
// Virtual, and Diagnostic are all generated from hume-engine
// (hume-engine/src/theme/{ui_scopes.rs,mod.rs,diagnostic_scopes.rs}, via
// ./lib/vocabulary.generated.js) — a scope renamed there fails `cargo test
// -p hume-engine theme_vocabulary_js_matches_loader`, not silently here.
// Only syntax/markup and Diff remain hand-maintained: syntax/markup are
// tree-sitter capture names HUME has no fixed enum for (runtime/themes/
// sand.toml is the de-facto catalog for those), and Diff comes from Scheme
// (runtime/plugins/core/git-diff/lib/render.scm), not Rust.
import {
  CURSOR_LADDERS, CURSOR_MATCH_SCOPES, DIAGNOSTIC_SCOPES, UI_SCOPES, VIRTUAL_SCOPES,
} from "./lib/vocabulary.generated.js";
import { Theme } from "./lib/theme.js";

// The 8 fallback-ladder scopes come from CURSOR_LADDERS (generated from
// cursor_ladder_ids/CURSOR_MODES in hume-engine/src/theme/mod.rs) rather
// than a second hand-typed list: index 1 of any mode's secondary/primary
// array is that ladder's own common root ("ui.cursor"/"ui.cursor.primary"),
// index 0 is the mode-specific rung — cursor_ladder_ids' own stable return
// shape. The chain keys themselves come from CURSOR_LADDERS too (in
// CURSOR_MODES order) rather than a second hand-typed mode list.
const CURSOR_CHAINS = Object.keys(CURSOR_LADDERS);

export const SCOPES = [
  // `ui.cursorline` is threaded back in immediately before
  // `ui.cursorline.primary`, its documented position — it is resolved only
  // as a dot-fallback parent, never by its own name, so `ui_scopes.rs`
  // deliberately leaves it out of `UI_SCOPES` (see that module's own doc).
  ["UI", UI_SCOPES.flatMap(id => id === "ui.cursorline.primary" ? ["ui.cursorline", id] : [id])],
  ["Cursor", [
    CURSOR_LADDERS.normal.secondary[1],
    ...CURSOR_CHAINS.map(c => CURSOR_LADDERS[c].secondary[0]),
    CURSOR_LADDERS.normal.primary[1],
    ...CURSOR_CHAINS.map(c => CURSOR_LADDERS[c].primary[0]),
    ...CURSOR_MATCH_SCOPES,
  ]],
  ["Keywords", [
    "keyword", "keyword.control", "keyword.control.conditional",
    "keyword.control.repeat", "keyword.control.import", "keyword.control.return",
    "keyword.control.exception", "keyword.operator", "keyword.directive",
    "keyword.function", "keyword.storage", "keyword.storage.type",
    "keyword.storage.modifier", "operator",
  ]],
  ["Types", [
    "type", "type.builtin", "type.parameter", "type.enum", "type.enum.variant",
    "constructor", "tag", "tag.builtin", "tag.attribute", "attribute",
    "namespace", "module",
  ]],
  ["Literals", [
    "constant", "constant.builtin", "constant.builtin.boolean",
    "constant.character", "constant.character.escape", "constant.numeric",
    "constant.numeric.integer", "constant.numeric.float",
    "string", "string.regexp", "string.special", "string.special.symbol",
    "string.special.path", "string.special.url",
    "comment", "comment.line", "comment.block", "comment.block.documentation",
  ]],
  ["Names", [
    "variable", "variable.builtin", "variable.parameter", "variable.other",
    "variable.other.member", "label",
    "punctuation", "punctuation.bracket", "punctuation.delimiter", "punctuation.special",
    "function", "function.builtin", "function.method", "function.macro", "function.special",
    "special",
  ]],
  ["Markup", [
    "markup.heading", "markup.heading.1", "markup.heading.2", "markup.heading.3",
    "markup.heading.4", "markup.heading.5", "markup.heading.6", "markup.heading.marker",
    "markup.heading.1.marker", "markup.heading.2.marker", "markup.heading.3.marker",
    "markup.heading.4.marker", "markup.heading.5.marker", "markup.heading.6.marker",
    "markup.heading.1.text", "markup.heading.2.text", "markup.heading.3.text",
    "markup.heading.4.text", "markup.heading.5.text", "markup.heading.6.text",
    "markup.heading.1.line", "markup.heading.2.line", "markup.heading.3.line",
    "markup.heading.4.line", "markup.heading.5.line", "markup.heading.6.line",
    "markup.bold", "markup.italic", "markup.strikethrough",
    "markup.link", "markup.link.url", "markup.link.text", "markup.link.label",
    "markup.quote", "markup.raw", "markup.raw.block", "markup.raw.block.line", "markup.raw.inline",
    "markup.list", "markup.list.checked", "markup.list.unchecked",
  ]],
  ["Diff", ["diff.plus", "diff.minus", "diff.delta",
            "diff.plus.line", "diff.minus.line", "diff.delta.line",
            "diff.plus.word", "diff.minus.word"]],
  // HUME reads these; ui.virtual.ruler/.wrap/.jump-label and the per-kind
  // ui.virtual.inlay-hint.parameter/.type are Helix scopes HUME doesn't
  // read yet, so they're deliberately left out here — see the Themes
  // section of the user manual's Configuration page.
  ["Virtual", VIRTUAL_SCOPES],
  // Shape and rationale (EOL summary, gutter bare names) documented on
  // hume-engine/src/theme/diagnostic_scopes.rs's own ALL constant.
  ["Diagnostic", DIAGNOSTIC_SCOPES],
];

export const ALL_SCOPES = SCOPES.flatMap(([, items]) => items);

const DEFAULT_PAL = {
  black: "#1a1b26", red: "#f7768e", green: "#9ece6a", yellow: "#e0af68",
  blue: "#7aa2f7", magenta: "#bb9af7", cyan: "#7dcfff", white: "#c0caf5",
  orange: "#ff9e64", gray: "#565f89", "light-gray": "#a9b1d6", "dark-gray": "#33374c",
  heading_1_bg: "#293147", heading_2_bg: "#272e43", heading_3_bg: "#262b3f",
  heading_4_bg: "#24283b", heading_5_bg: "#222637", heading_6_bg: "#202333",
  code_block_bg: "#262734",
};

const DEFAULT_SC = {
  "ui.background": { bg: "black" }, "ui.text": "white", "ui.cursor": { fg: "black", bg: "blue" },
  "ui.text.focus": { fg: "black", bg: "blue" },
  // `.normal`/`.select` (secondary) and `.primary`/`.primary.normal`/
  // `.primary.select` fill out the six-scope cursor ladder `cursor_ladder`
  // resolves (hume-engine/src/theme/mod.rs) — see the "Cursor" group in
  // SCOPES above. `ui.cursor.insert`/`ui.cursor.primary.insert` are
  // deliberately absent: undefined is what makes HUME's default
  // `insert-cursor-shape = bar` show the real terminal cursor through
  // instead of a themed block (`cursorColors` in lib/theme.js).
  "ui.cursor.normal": { fg: "black", bg: "blue" },
  "ui.cursor.select": { fg: "black", bg: "yellow" },
  "ui.cursor.primary": { fg: "black", bg: "cyan" },
  "ui.cursor.primary.normal": { fg: "black", bg: "light-gray" },
  "ui.cursor.primary.select": { fg: "black", bg: "orange" },
  "ui.cursor.match": { fg: "yellow", bg: "#3a371a", modifiers: ["bold"] }, "ui.selection": { bg: "dark-gray" },
  "ui.selection.primary": { bg: "gray" }, "ui.cursor.match.search": { fg: "orange", bg: "#3a2a14" }, "ui.gutter": "gray", "ui.gutter.selected": "gray", "ui.linenr": "gray",
  "ui.linenr.selected": "yellow",
  "ui.statusline": { fg: "white", bg: "dark-gray" },
  "ui.statusline.active": { fg: "white", bg: "dark-gray" },
  "ui.statusline.inactive": { fg: "gray", bg: "dark-gray" },
  "ui.statusline.normal": { fg: "black", bg: "blue" },
  "ui.statusline.insert": { fg: "black", bg: "green" },
  "ui.statusline.select": { fg: "black", bg: "yellow" },
  "ui.statusline.search": { fg: "black", bg: "magenta" },
  "ui.statusline.command": { fg: "black", bg: "cyan" },
  "ui.statusline.sift": { fg: "black", bg: "orange" },
  "ui.statusline.separator": "gray",
  "ui.popup": { fg: "white", bg: "dark-gray" },
  "ui.popup.scroll": { fg: "yellow", bg: "dark-gray" },
  "ui.context": { bg: "dark-gray" },
  "ui.menu": { fg: "white", bg: "dark-gray" },
  "ui.menu.selected": { fg: "black", bg: "blue" },
  "ui.menu.scroll": { fg: "yellow", bg: "dark-gray" },
  "ui.window": "gray", "ui.window.focused": "orange",
  "ui.tabline": "gray", "ui.tabline.active": { fg: "black", bg: "orange" },
  "ui.bufferline": "gray", "ui.bufferline.active": { fg: "black", bg: "orange" },
  "ui.cursorline": { bg: "dark-gray" }, "ui.cursorline.primary": { bg: "dark-gray" },
  "ui.virtual": "gray", "ui.virtual.indent-guide": "gray",
  "ui.virtual.whitespace": "gray", "ui.virtual.inlay-hint": "gray",
  // Deliberately loud, not muted like its Virtual siblings above — this is
  // the stand-in for a character the terminal must never show as itself
  // (a bidi override among them), and it has to catch the eye.
  "ui.virtual.invisible": { fg: "black", bg: "red" },
  keyword: "magenta", "keyword.control": "magenta",
  "keyword.control.conditional": "magenta", "keyword.control.repeat": "magenta",
  "keyword.control.import": "magenta", "keyword.control.return": "magenta",
  "keyword.control.exception": "magenta", "keyword.operator": "cyan",
  "keyword.directive": "magenta", "keyword.function": "magenta",
  "keyword.storage": "magenta", "keyword.storage.type": "magenta",
  "keyword.storage.modifier": "magenta", operator: "cyan",
  type: "yellow", "type.builtin": "yellow", "type.parameter": "yellow",
  "type.enum": "yellow", "type.enum.variant": "yellow", constructor: "yellow",
  tag: "red", "tag.builtin": "red", "tag.attribute": "yellow", attribute: "yellow",
  namespace: "magenta", module: "magenta",
  constant: "orange", "constant.builtin": { fg: "orange", modifiers: ["bold"] },
  "constant.builtin.boolean": { fg: "orange", modifiers: ["bold"] },
  "constant.character": "orange", "constant.character.escape": "magenta",
  "constant.numeric": "orange", "constant.numeric.integer": "orange",
  "constant.numeric.float": "orange",
  string: "green", "string.regexp": "cyan", "string.special": "cyan",
  "string.special.symbol": "cyan", "string.special.path": "cyan",
  "string.special.url": { fg: "blue", modifiers: ["underlined"] },
  comment: { fg: "gray", modifiers: ["italic"] },
  "comment.line": { fg: "gray", modifiers: ["italic"] },
  "comment.block": { fg: "gray", modifiers: ["italic"] },
  "comment.block.documentation": { fg: "gray", modifiers: ["italic"] },
  variable: "white", "variable.builtin": "red", "variable.parameter": "orange",
  "variable.other": "white", "variable.other.member": "white",
  label: "cyan", punctuation: "light-gray",
  "punctuation.bracket": "light-gray", "punctuation.delimiter": "light-gray",
  "punctuation.special": "yellow",
  "function": "blue", "function.builtin": "blue", "function.method": "blue",
  "function.macro": "cyan", "function.special": "cyan", special: "yellow",
  "markup.heading": { fg: "blue", modifiers: ["bold"] },
  "markup.heading.1": { fg: "blue", modifiers: ["bold"] },
  "markup.heading.2": { fg: "blue", modifiers: ["bold"] },
  "markup.heading.3": "blue", "markup.heading.4": "blue", "markup.heading.5": "blue",
  "markup.heading.6": "gray", "markup.heading.marker": "gray",
  "markup.heading.1.marker": { fg: "blue", modifiers: ["reversed"] },
  "markup.heading.2.marker": { fg: "blue", modifiers: ["reversed"] },
  "markup.heading.3.marker": { fg: "blue", modifiers: ["reversed"] },
  "markup.heading.4.marker": { fg: "blue", modifiers: ["reversed"] },
  "markup.heading.5.marker": { fg: "blue", modifiers: ["reversed"] },
  "markup.heading.6.marker": { fg: "gray", modifiers: ["reversed"] },
  "markup.heading.1.text": { fg: "blue", modifiers: ["bold"] },
  "markup.heading.2.text": { fg: "blue", modifiers: ["bold"] },
  "markup.heading.3.text": { fg: "blue", modifiers: ["bold"] },
  "markup.heading.4.text": { fg: "blue", modifiers: ["bold"] },
  "markup.heading.5.text": { fg: "blue", modifiers: ["bold"] },
  "markup.heading.6.text": { fg: "gray", modifiers: ["bold"] },
  "markup.heading.1.line": { bg: "heading_1_bg" }, "markup.heading.2.line": { bg: "heading_2_bg" },
  "markup.heading.3.line": { bg: "heading_3_bg" }, "markup.heading.4.line": { bg: "heading_4_bg" },
  "markup.heading.5.line": { bg: "heading_5_bg" }, "markup.heading.6.line": { bg: "heading_6_bg" },
  "markup.bold": { fg: "orange", modifiers: ["bold"] },
  "markup.italic": { fg: "magenta", modifiers: ["italic"] },
  "markup.strikethrough": { modifiers: ["crossed_out"] },
  "markup.link": { fg: "cyan", modifiers: ["underlined"] },
  "markup.link.url": { fg: "cyan", modifiers: ["underlined"] },
  "markup.link.text": "magenta", "markup.link.label": "magenta",
  "markup.quote": { fg: "gray", modifiers: ["italic"] },
  "markup.raw": "magenta", "markup.raw.block": "white", "markup.raw.inline": "magenta",
  "markup.raw.block.line": { bg: "code_block_bg" },
  "markup.list": "red", "markup.list.checked": "green", "markup.list.unchecked": "gray",
  "diff.plus": "green", "diff.minus": "red", "diff.delta": "yellow",
  "diff.plus.line": { bg: "green" }, "diff.minus.line": { fg: "white", bg: "red" },
  "diff.delta.line": { bg: "yellow" },
  "diff.plus.word": { fg: "white", bg: "green", modifiers: ["bold"] },
  "diff.minus.word": { fg: "white", bg: "red", modifiers: ["bold", "crossed_out"] },
  "diagnostic.error": "red", "diagnostic.warning": "yellow",
  "diagnostic.info": "blue", "diagnostic.hint": "cyan",
  "diagnostic.error.message": { fg: "black", bg: "red" },
  "diagnostic.warning.message": { fg: "black", bg: "yellow" },
  "diagnostic.info.message": { fg: "black", bg: "blue" },
  "diagnostic.hint.message": { fg: "black", bg: "cyan" },
  "diagnostic.error.message-text": "red",
  "diagnostic.warning.message-text": "yellow",
  "diagnostic.info.message-text": "blue",
  "diagnostic.hint.message-text": "cyan",
  "error.diagnostic.inline": "red",
  "warning.diagnostic.inline": "yellow",
  "info.diagnostic.inline": "blue",
  "hint.diagnostic.inline": "cyan",
  // Bare gutter names — dotless, so `lookupRaw`'s dot-trim fallback gives
  // them nowhere to fall back to; leaving these unset makes the gutter dot
  // render a hardcoded grey instead of a themed color (`EditorPane.jsx`).
  error: "red", warning: "yellow", info: "blue", hint: "cyan",
};

export const DEFAULT_THEME = Theme.from({ palette: DEFAULT_PAL, scopes: DEFAULT_SC });
