//! A file drawn by a real plugin, for the benches of a plugin's render.

use std::path::Path;

use hume_engine::pipeline::RenderContext;
use termina::event::{Event, Modifiers, MouseEvent, MouseEventKind};

use super::{Keys, assert_setup_clean, plugin_editor, settle_until};
use crate::editor::{Editor, geometry};

/// A plugin a [`PluginRenderBench`] loads: the `init.scm` that loads it as a
/// user's does, and the store its render fills. `skips_painted` says its
/// render does nothing on a text and view it has painted, so a render it
/// is to time follows [`PluginRenderBench::touch`].
pub(super) struct BenchPlugin {
    pub(super) init: &'static str,
    pub(super) store: PluginStore,
    pub(super) skips_painted: bool,
}

/// The decoration store a plugin fills for the focused buffer, by the
/// plugin's decoration source.
#[derive(Clone, Copy)]
pub(super) enum PluginStore {
    Conceals(&'static str),
    ExtraHighlights(&'static str),
}

impl PluginStore {
    /// How many entries the store holds for the focused buffer.
    pub(super) fn count(self, editor: &Editor) -> usize {
        let bid = editor.focused_buffer_id();
        let decorations = &editor.state.config.decorations;
        match self {
            Self::Conceals(source) => decorations.conceals_for(source, bid).len(),
            Self::ExtraHighlights(source) => decorations.extra_highlights_for(source, bid).len(),
        }
    }

    /// Empties the store for the focused buffer.
    fn clear(self, editor: &mut Editor) {
        let bid = editor.focused_buffer_id();
        let decorations = &mut editor.state.config.decorations;
        match self {
            Self::Conceals(source) => decorations.set_conceals(source.into(), bid, Vec::new()),
            Self::ExtraHighlights(source) => {
                decorations.set_extra_highlights(source.into(), bid, Vec::new());
            }
        }
    }
}

/// A headless editor started as a user's would, with a plugin loaded by its
/// `init.scm`, showing a file the plugin has drawn. Built by
/// [`markdown_preview_bench`](super::markdown_preview::markdown_preview_bench)
/// or [`colorizer_bench`](super::colorizer::colorizer_bench).
pub struct PluginRenderBench {
    pub(super) editor: Editor,
}

impl PluginRenderBench {
    /// Writes `text` to `<root>/<file_name>` and `plugin`'s `init.scm` to
    /// `<root>/config/init.scm`, then starts the editor on the file at
    /// `size`, width by height, with `<root>/data/` as its data dir and the
    /// repo's `runtime/`. Once the plugin has drawn, its store is emptied
    /// and refilled by one [`Self::render`]; `paints` says the sample has
    /// something to draw.
    ///
    /// # Panics
    /// Panics if the editor cannot start, a sample that `paints` is not
    /// drawn, a pending timer outlasts the wait, or the setup logs an error.
    pub(super) fn drawn(
        root: &Path,
        plugin: &BenchPlugin,
        file_name: &str,
        text: &str,
        (width, height): (u16, u16),
        paints: bool,
    ) -> Self {
        let mut editor = plugin_editor(root, plugin.init, file_name, text);
        editor.resize_terminal(width, height);
        let mut bench = Self { editor };
        settle_until(&mut bench.editor, |editor| {
            !paints || plugin.store.count(editor) > 0
        });
        // The hook the timed loop fires renders on its own: with the store
        // emptied, only that render can refill it.
        plugin.store.clear(&mut bench.editor);
        if plugin.skips_painted {
            bench.touch();
        }
        bench.render();
        if paints {
            assert!(
                plugin.store.count(&bench.editor) > 0,
                "the viewport hook drew nothing"
            );
        }
        assert_setup_clean(&bench.editor);
        bench
    }

    /// The focused pane's `on-viewport-changed`, fired as its debounce timer
    /// fires it, and settled: one render of the visible lines.
    pub fn render(&mut self) {
        let pid = self.editor.view.focused_pane();
        self.editor.queue_viewport_change(pid);
        self.editor.settle();
    }

    /// Deletes the focused pane's selection and undoes it, then draws the
    /// frame: the text is as it was, at a new generation, so the next
    /// [`Self::render`] paints it in full.
    pub fn touch(&mut self) {
        for command in ["delete-char-forward", "undo"] {
            self.editor
                .execute_keymap_command(command, hume_core::Count::UNTYPED, false);
        }
        self.editor.settle();
        self.editor.prepare_frame(&mut RenderContext::new());
    }

    /// [`Self::render`], then the frame that draws what it set.
    pub fn render_then_frame(&mut self) {
        self.render();
        std::hint::black_box(self.editor.prepare_frame(&mut RenderContext::new()));
    }

    /// How many whole pages of lines lie below the focused pane's viewport,
    /// a page being the pane's text height, the distance `page-down` scrolls.
    pub fn screens_below(&mut self) -> usize {
        let pid = self.editor.view.focused_pane();
        let height = usize::from(self.editor.state.pane_size(&self.editor.view, pid).height());
        let shown =
            geometry::shown_lines(&mut self.editor.state, &mut self.editor.view, pid).visible;
        let bid = self.editor.view.panes[pid].buffer_id();
        let lines = self
            .editor
            .state
            .buffers
            .get(bid)
            .text()
            .content_line_count();
        lines.end_exclusive().lines_since(shown.end) / height
    }

    /// One `page-down`, the frame drawn after it, then
    /// [`Self::render_then_frame`]. Called while [`Self::screens_below`] is
    /// at least 1, every line the render paints is one the plugin has not
    /// painted before.
    pub fn scroll_render_then_frame(&mut self) {
        self.editor
            .execute_keymap_command("page-down", hume_core::Count::UNTYPED, false);
        self.editor.prepare_frame(&mut RenderContext::new());
        self.render_then_frame();
    }

    /// One wheel notch down over the focused pane, the frame drawn after it,
    /// then [`Self::render_then_frame`]: the render shows the lines the
    /// last one showed, moved up by `mouse-scroll-lines`, and as many new
    /// ones below.
    pub fn wheel_render_then_frame(&mut self) {
        let wheel = MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: 0,
            row: 0,
            modifiers: Modifiers::NONE,
        };
        self.editor.handle_input(Event::Mouse(wheel));
        self.editor.prepare_frame(&mut RenderContext::new());
        self.render_then_frame();
    }

    /// Turns soft wrap off for every pane and draws a frame, so a wheel notch
    /// scrolls by buffer lines however long they are.
    pub fn wrap_off(&mut self) {
        Keys::parse(":set global wrap-mode=none<ret>").press(&mut self.editor);
        self.editor.prepare_frame(&mut RenderContext::new());
    }

    /// The first buffer line the focused pane shows.
    pub fn top_line(&mut self) -> usize {
        let pid = self.editor.view.focused_pane();
        geometry::shown_lines(&mut self.editor.state, &mut self.editor.view, pid)
            .visible
            .start
            .index()
    }

    /// The chars `core:colorizer` walks to paint the focused pane with no
    /// line skipped: every char of the lines it shows, newlines left out.
    pub fn walked_chars(&mut self) -> usize {
        let pid = self.editor.view.focused_pane();
        let shown =
            geometry::shown_lines(&mut self.editor.state, &mut self.editor.view, pid).visible;
        let bid = self.editor.view.panes[pid].buffer_id();
        let text = self.editor.state.buffers.get(bid).text();
        shown
            .iter()
            .map(|line| {
                let lines = text.lines();
                lines
                    .newline(line)
                    .offset()
                    .chars_since(lines.start(line).offset())
            })
            .sum()
    }

    /// How many scope names the session's registry holds: it grows when a
    /// render names a scope the session has not seen.
    pub fn scope_count(&self) -> usize {
        self.editor.view.registry.len()
    }
}
