//! Label rendering: a per-pane LABEL-kind `DecorationSource` fed with the
//! labels of the pane's label read, keyed by line so `decorations_for_line`
//! is a plain map lookup.

use rustc_hash::FxHashMap;

use hume_engine::lock::SharedSlot;
use hume_engine::providers::{CellLabel, Decoration, DecorationKinds, DecorationSource};
use hume_rope::line::ContentLine;

pub(crate) type LabelMap = SharedSlot<FxHashMap<ContentLine, Vec<CellLabel>>>;

pub(crate) struct PaneLabels {
    pub(crate) data: LabelMap,
}

impl DecorationSource for PaneLabels {
    fn kinds(&self) -> DecorationKinds {
        DecorationKinds::LABEL
    }

    fn decorations_for_line(&self, line_idx: ContentLine, out: &mut Vec<Decoration>) {
        if let Some(labels) = self.data.read().get(&line_idx) {
            out.extend(labels.iter().copied().map(Decoration::Label));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hume_engine::types::ScopeId;
    use hume_rope::column::ByteCol;

    fn label(at: usize, glyph: char) -> CellLabel {
        CellLabel {
            at: ByteCol::new(at),
            glyph,
            scope: ScopeId(7),
        }
    }

    #[test]
    fn pane_labels_answers_its_line_and_nothing_else() {
        let provider = PaneLabels {
            data: SharedSlot::new(FxHashMap::default()),
        };
        provider.data.set(FxHashMap::from_iter([(
            ContentLine::new(2),
            vec![label(0, 'a'), label(1, 'b')],
        )]));

        let mut out = Vec::new();
        provider.decorations_for_line(ContentLine::new(1), &mut out);
        assert!(out.is_empty());

        provider.decorations_for_line(ContentLine::new(2), &mut out);
        let labels: Vec<CellLabel> = out
            .iter()
            .map(|d| match d {
                Decoration::Label(label) => *label,
                _ => panic!("a label source emitted another kind"),
            })
            .collect();
        assert_eq!(labels, [label(0, 'a'), label(1, 'b')]);
        assert_eq!(provider.kinds(), DecorationKinds::LABEL);
    }
}
