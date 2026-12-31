//! `EditorHostImpl`'s global settings, statusline config, and the Scheme
//! eval budget.

use hume_core::{BufferId, BufferOptionWrite, OptionInput, OptionValue, ScopeStyleInput};

use super::EditorHostImpl;
use crate::editor::buffer::Buffer;
use crate::editor::settings::{OptionAccess, buffer_target, global_key, ops, read_global};
use crate::editor::theme;
use hume_scripting::host::{BufferOptionReads, BufferOptionWrites, SettingsReads, SettingsWrites};

impl EditorHostImpl<'_> {
    /// `bid`'s buffer, or `Err` for a stale id. The writers this guards
    /// panic on a stale id, and a read must not fall back to the global
    /// value for a buffer that went away.
    fn live_buffer(&self, bid: BufferId) -> Result<&Buffer, String> {
        self.buffer(bid)
            .ok_or_else(|| format!("invalid buffer id {bid:?}"))
    }
}

impl<'a> SettingsReads for EditorHostImpl<'a> {
    fn get_global_option(&self, key: &str) -> Result<OptionValue, String> {
        let key = global_key(key, OptionAccess::Read)?;
        Ok(read_global(key, &self.state.settings).value())
    }

    fn script_command_budget_ms(&self) -> u64 {
        self.state.settings.script_command_budget_ms as u64
    }
}

impl<'a> SettingsWrites for EditorHostImpl<'a> {
    fn set_global_option(
        &mut self,
        _permit: &hume_scripting::OutsidePermit,
        key: &str,
        value: OptionInput,
        origin: hume_core::ConfigOrigin,
    ) -> Result<(), String> {
        let key = global_key(key, OptionAccess::Write)?;
        ops::apply_global(self.state, self.view, key, &value, origin)
    }

    fn set_scope_styles(
        &mut self,
        styles: Vec<ScopeStyleInput>,
        origin: hume_core::ConfigOrigin,
    ) -> Result<(), String> {
        theme::set_scope_styles(self.state, self.view, &styles, origin)
    }
}

impl<'a> BufferOptionReads for EditorHostImpl<'a> {
    fn get_buffer_option(&self, key: &str, bid: BufferId) -> Result<OptionValue, String> {
        let target = buffer_target(key, OptionAccess::Read)?;
        let buf = self.live_buffer(bid)?;
        Ok(ops::read_buffer_target(self.state, buf, target).value())
    }
}

impl<'a> BufferOptionWrites for EditorHostImpl<'a> {
    fn set_buffer_option(
        &mut self,
        key: &str,
        value: OptionInput,
        bid: BufferId,
        behalf: hume_core::Behalf,
    ) -> Result<BufferOptionWrite, String> {
        let target = buffer_target(key, OptionAccess::Write)?;
        self.live_buffer(bid)?;
        ops::apply_buffer_target(self.state, bid, target, &value, behalf)
    }
}
