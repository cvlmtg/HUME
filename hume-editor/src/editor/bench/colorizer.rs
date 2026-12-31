//! Color literals drawn by `core:colorizer`, for `benches/colorizer.rs`.

use std::path::Path;

use super::plugin_render::{BenchPlugin, PluginRenderBench, PluginStore};

/// The text [`colorizer_bench`] opens. Every sample but the minified one and
/// the theme is 5,000 lines.
#[derive(Clone, Copy, Debug)]
pub enum ColorizerSample {
    /// Prose with no color literal, in a `.txt` file.
    Prose,
    /// One `#rrggbb` per line, each line's color distinct, in a `.txt` file.
    Hex,
    /// One `oklch(<lightness> 0.4 <hue>)` per line, outside sRGB, in a `.txt`
    /// file. The hue is distinct on each line and the lightness cycles over
    /// 60%-80%: at one lightness every hue maps onto one sRGB boundary curve
    /// of about 1,250 colors, so a page of lines can show none the session
    /// has not styled.
    Oklch,
    /// One minified CSS line of this many chars, rules with a hex literal, an
    /// `rgb()` call and a color name each, then two short rules, in a `.css`
    /// file so names are looked up.
    Minified(usize),
    /// A [`Self::Minified`] line of the plugin's default render budget on
    /// every line, opened with that budget, so a render spends it all on the
    /// densest content.
    LongLines,
    /// Prose lines of this many chars with no color literal, in a `.txt`
    /// file: a render walks the whole screen, the chars
    /// [`PluginRenderBench::walked_chars`] counts.
    Screen(usize),
    /// A bundled theme with the longest `[palette]` table, in a `.toml`
    /// file: its scope lines name palette colors, and the table is below
    /// the first screen.
    Theme,
}

/// Lines of every [`ColorizerSample`] but the minified one and the theme.
const COLORIZER_LINES: usize = 5_000;

/// The rule a [`ColorizerSample::Minified`] line repeats.
const MINIFIED_RULE: &str = ".a{color:#fff;background:rgb(1,2,3);border-color:red}";

/// The default of `core:colorizer`'s `'max-render-chars`, read from the
/// plugin's own config call.
fn colorizer_default_budget() -> usize {
    const PLUGIN: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../runtime/plugins/core/colorizer/plugin.scm"
    ));
    let (_, after) = PLUGIN
        .split_once("'max-render-chars ")
        .expect("plugin.scm reads 'max-render-chars");
    after
        .split_whitespace()
        .next()
        .and_then(|default| default.parse().ok())
        .expect("'max-render-chars has a number for its default")
}

/// `chars` minified CSS chars: [`MINIFIED_RULE`] repeated, padded with
/// spaces.
fn minified_line(chars: usize) -> String {
    let mut line = MINIFIED_RULE.repeat(chars / MINIFIED_RULE.len());
    line.push_str(&" ".repeat(chars - line.len()));
    line
}

/// [`ColorizerSample::Prose`]'s line `n`, without its newline.
fn prose_line(n: usize) -> String {
    format!("Line {n} of plain prose, with no literal in it and only the number {n}.")
}

impl ColorizerSample {
    fn file_name(self) -> String {
        match self {
            Self::Prose => "prose.txt".into(),
            Self::Hex => "hex.txt".into(),
            Self::Oklch => "oklch.txt".into(),
            Self::Minified(chars) => format!("minified_{chars}.css"),
            Self::LongLines => "long_lines.css".into(),
            Self::Screen(chars) => format!("screen_{chars}.txt"),
            Self::Theme => "theme.toml".into(),
        }
    }

    fn text(self) -> String {
        let lines =
            |line: &dyn Fn(usize) -> String| (0..COLORIZER_LINES).map(line).collect::<String>();
        match self {
            Self::Prose => lines(&|n| format!("{}\n", prose_line(n))),
            // An odd step is invertible modulo 2^24, so no two lines share a color.
            Self::Hex => lines(&|n| {
                format!(
                    "Line {n} sets the color #{:06x} on item {n}.\n",
                    n * 0x01_0101 % 0x100_0000
                )
            }),
            Self::Oklch => lines(&|n| {
                let lightness = 60 + n % 21;
                let hue = n as f64 * 360.0 / COLORIZER_LINES as f64;
                format!("Line {n} sets oklch({lightness}% 0.4 {hue:.3}) on item {n}.\n")
            }),
            Self::Minified(chars) => {
                format!(
                    "{}\n.b{{color:blue}}\n.c{{margin:0}}\n",
                    minified_line(chars)
                )
            }
            Self::LongLines => {
                let line = minified_line(colorizer_default_budget());
                lines(&|_| format!("{line}\n"))
            }
            Self::Screen(chars) => lines(&|n| {
                let line: String = prose_line(n).chars().cycle().take(chars).collect();
                format!("{line}\n")
            }),
            Self::Theme => include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../runtime/themes/github_dark.toml"
            ))
            .to_owned(),
        }
    }
}

/// `core:colorizer`, with a render budget no sample reaches.
const COLORIZER: BenchPlugin = BenchPlugin {
    init: "(load-plugin! \"core:stdlib\")\n\
     (load-plugin! \"core:colorizer\" #:config (hashmap (make-default-comparator) 'max-render-chars 1000000))\n",
    store: PluginStore::ExtraHighlights("colorizer"),
    skips_painted: true,
};

/// `core:colorizer` with its default render budget.
const COLORIZER_DEFAULT: BenchPlugin = BenchPlugin {
    init: "(load-plugin! \"core:stdlib\")\n(load-plugin! \"core:colorizer\")\n",
    store: PluginStore::ExtraHighlights("colorizer"),
    skips_painted: true,
};

/// A [`PluginRenderBench`] on `sample`, with `core:colorizer` loaded.
///
/// # Panics
/// Panics as [`PluginRenderBench::drawn`] does.
pub fn colorizer_bench(
    root: &Path,
    sample: ColorizerSample,
    width: u16,
    height: u16,
) -> PluginRenderBench {
    let plugin = match sample {
        ColorizerSample::LongLines => &COLORIZER_DEFAULT,
        _ => &COLORIZER,
    };
    PluginRenderBench::drawn(
        root,
        plugin,
        &sample.file_name(),
        &sample.text(),
        (width, height),
        !matches!(sample, ColorizerSample::Prose | ColorizerSample::Screen(_)),
    )
}
