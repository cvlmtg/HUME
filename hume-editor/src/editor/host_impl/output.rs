//! `EditorHostImpl`'s terminal-safety state around `#:inline-output`
//! commands.

use crate::editor::inline_output::Entered;
use crate::editor::registry::{MappableCommand, ScriptCommand, ScriptFunction};
use crate::editor::tui::ActiveTui;

use super::EditorHostImpl;
use hume_scripting::host::{ClaimRefused, InlineOutput, TerminalWrites};

impl<'a> TerminalWrites for EditorHostImpl<'a> {
    fn claim_terminal(&mut self) -> Result<(), ClaimRefused> {
        // Whichever host armed the open frame. Entry reads the frame's own
        // captured `tui`, not `self.tui`: this must work correctly even on a
        // host with no inline-output authority (`EditorHostImpl::new`)
        // completing a bracket a *different*, real host armed; see
        // `ActiveTui`'s own doc.
        if !self.state.inline_output.is_open() {
            return Err(ClaimRefused::NoFrame);
        }
        let Some((name, tui)) = self.state.inline_output.needs_enter() else {
            return Ok(());
        };
        let kitty = self.state.kitty_enabled();
        let entered = match tui {
            ActiveTui::On(term) => {
                let screen = hume_platform::terminal::enter_inline_output(
                    term,
                    name,
                    kitty,
                    self.state.mouse_reporting(),
                )
                .map_err(|e| {
                    // A failed enter may have left and re-entered the alt
                    // screen, which clears it.
                    self.state.force_full_redraw = true;
                    ClaimRefused::Enter(format!("inline-output enter failed: {e}"))
                })?;
                Entered::Screen(screen)
            }
            #[cfg(test)]
            ActiveTui::Headless => Entered::Headless { kitty },
        };
        self.state.inline_output.mark_entered(entered);
        Ok(())
    }
}

impl<'a> InlineOutput for EditorHostImpl<'a> {
    fn arm_inline_output(&mut self, name: &str) -> Option<usize> {
        // No inline-output authority at all (`EditorHostImpl::new`), checked
        // first so a `declared` match never pushes a frame this host has no
        // standing to decide the captured device for. Computed as
        // `ActiveTui` up front (rather than keeping a `&Tui` borrow of
        // `self.tui` alive) so the `self.state` reads below aren't fighting
        // it for `self`.
        let active_tui = self.tui.as_ref()?.as_active();
        // What `call!` reaches: a script command or a script function. A
        // typed command is not `call!`-reachable, so matching one here would
        // arm for a path that can't happen.
        let registry = &self.state.config.registry;
        let declared = matches!(
            registry.get_mappable(name),
            Some(MappableCommand::ScriptBacked(ScriptCommand {
                body: hume_scripting::ScriptCmdBody {
                    inline_output: true,
                    ..
                },
                ..
            }))
        ) || matches!(
            registry.get_function(name),
            Some(ScriptFunction::Defined {
                body: hume_scripting::ScriptFnBody {
                    inline_output: true,
                    ..
                },
                ..
            })
        );
        if !declared {
            return None;
        }
        Some(self.state.inline_output.push(name, active_tui))
    }

    fn truncate_inline_output(&mut self, depth: usize) {
        self.state.inline_output.truncate(depth);
    }
}
