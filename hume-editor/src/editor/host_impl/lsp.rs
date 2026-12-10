//! `EditorHostImpl`'s LSP server introspection.

use hume_core::{BufferId, HostToken, LspFeature};

use super::EditorHostImpl;
use hume_lsp::backend::ServerId;
use hume_scripting::host::{
    LocationPlace, LspReads, LspRegistryReads, LspWrites, PositionParams, RangeParams,
    RangesParams, ShownHandle, TrackedHold,
};
use hume_scripting::{CapabilityQuery, ServerRef};

use crate::editor::lsp::{introspect, params};

impl<'a> LspRegistryReads for EditorHostImpl<'a> {
    fn lsp_method_feature(&self, method: &str) -> Option<LspFeature> {
        introspect::method_feature(method)
    }

    fn lsp_server_claim(
        &self,
        name: &hume_core::ServerName,
    ) -> hume_core::Claim<hume_core::ServerRegistrationTie> {
        crate::editor::lsp::introspect::server_claim(&self.state.lsp, name)
    }

    fn new_supersede_key(&mut self) -> hume_scripting::host::SupersedeKey {
        self.state.lsp.new_supersede_key()
    }

    fn lsp_language_lists(&self, language: &str) -> hume_core::LanguageLists {
        crate::editor::lsp::introspect::language_lists(&self.state.lsp, language)
    }
}

impl<'a> LspReads for EditorHostImpl<'a> {
    fn lsp_capabilities(&self, server: ServerId) -> Option<std::sync::Arc<serde_json::Value>> {
        introspect::capabilities(&self.state.lsp, server)
    }

    fn lsp_capability(
        &self,
        server: ServerId,
        query: CapabilityQuery<'_>,
    ) -> Option<std::sync::Arc<serde_json::Value>> {
        introspect::capability(&self.state.lsp, server, query)
    }

    fn lsp_servers(&self, bid: BufferId) -> Result<Vec<ServerRef>, String> {
        introspect::servers(self.state, bid)
    }

    fn lsp_route(
        &self,
        bid: BufferId,
        feature: Option<LspFeature>,
        method: Option<&str>,
    ) -> Result<hume_scripting::LspRoute, String> {
        introspect::route_servers(self.state, bid, feature, method)
    }

    fn lsp_server_status(&self) -> Vec<hume_scripting::LspServerStatusEntry> {
        crate::editor::lsp::introspect::server_status(&self.state.lsp)
    }

    fn lsp_position_params(&self, pane: ShownHandle) -> Result<PositionParams, String> {
        let t = self.shown(pane)?;
        Ok(params::position_params(self.state, self.view, t))
    }

    fn tracked_position_params(&self, token: HostToken) -> Option<PositionParams> {
        let (bid, offset) = self
            .state
            .panes
            .tracked
            .position(token, &self.state.buffers)?;
        params::offset_params(self.state, bid, offset)
    }

    fn lsp_primary_range_params(&self, pane: ShownHandle) -> Result<RangeParams, String> {
        let t = self.shown(pane)?;
        Ok(params::primary_range_params(self.state, self.view, t))
    }

    fn lsp_linewise_ranges_params(&self, pane: ShownHandle) -> Result<RangesParams, String> {
        let t = self.shown(pane)?;
        Ok(params::linewise_ranges_params(self.state, self.view, t))
    }

    fn lsp_location_places(
        &self,
        locs: &[(
            hume_scripting::json::JsonHandle,
            hume_rope::position_encoding::PositionEncoding,
        )],
    ) -> Result<Vec<LocationPlace>, String> {
        crate::editor::lsp::introspect::location_places(self.state, locs)
    }
}

impl<'a> LspWrites for EditorHostImpl<'a> {
    fn track_position(&mut self, pane: ShownHandle) -> Result<HostToken, String> {
        let t = self.shown(pane)?;
        let bid = t.bid(self.view);
        let text = self.state.buffers.get(bid).text();
        let head = t
            .state(&self.state.panes.entries, self.view)
            .view(text)
            .primary()
            .head();
        Ok(self.state.panes.tracked.track(bid, text, head))
    }

    fn untrack_position(&mut self, token: HostToken) {
        self.state.panes.tracked.untrack(token);
    }

    fn keep_tracked_position(&mut self, token: HostToken) {
        self.state.panes.tracked.keep(token);
    }

    fn hold_tracked_position(&mut self, token: HostToken) -> Option<TrackedHold> {
        self.state.panes.tracked.hold(token)
    }
}
