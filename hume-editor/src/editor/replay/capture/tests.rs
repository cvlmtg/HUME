use super::*;
use hume_editing::changeset::ChangeSetBuilder;
use hume_editing::edit::TextChange;
use hume_editing::text::BufferText;
use hume_rope::offset::{CharOffset, ExclusiveRange};
use pretty_assertions::assert_eq;
use test_fixtures::testing::at;

fn co(n: usize) -> CharOffset {
    CharOffset::new(n)
}

/// `text` with `insert` inserted at char `pos`, and the change that did it.
fn insert(text: &BufferText, pos: usize, insert: &str) -> (BufferText, ChangeSet) {
    let mut b = ChangeSetBuilder::new(text.end());
    b.retain_to(co(pos));
    b.insert(insert);
    let cs = b.finish();
    let after = cs.apply(text).expect("built for text");
    (after, cs)
}

/// What `text` holds in `start..head` and `head..end`, replaced by `new`.
fn replacing(
    text: &BufferText,
    (start, head, end): (usize, usize, usize),
    new: &str,
) -> (TextAroundHead, String) {
    let span = ExclusiveRange::new(co(start), co(end));
    (TextAroundHead::of(text, span, co(head)), new.to_string())
}

fn replacement(chain: DotChain) -> Option<(TextAroundHead, String)> {
    chain.finish().expect("the chain is intact")
}

#[test]
fn finish_extracts_the_replacement_at_the_origin() {
    let text = BufferText::from("abcd\n");
    let mut chain = DotChain::new(at(&text, 2), &text);
    let (after, cs) = insert(&text, 2, "X");
    chain.push(&TextChange::new(&text, &after, &cs));
    assert_eq!(replacement(chain), Some(replacing(&text, (2, 2, 2), "X")));
}

#[test]
fn a_second_push_composes_onto_the_first() {
    let text = BufferText::from("abcd\n");
    let mut chain = DotChain::new(at(&text, 2), &text);
    let (one, cs1) = insert(&text, 2, "X");
    chain.push(&TextChange::new(&text, &one, &cs1));
    let (two, cs2) = insert(&one, 3, "Y");
    chain.push(&TextChange::new(&one, &two, &cs2));
    assert_eq!(replacement(chain), Some(replacing(&text, (2, 2, 2), "XY")));
}

#[test]
fn an_edit_the_chain_did_not_record_breaks_it() {
    let text = BufferText::from("abcd\n");
    let mut chain = DotChain::new(at(&text, 2), &text);
    let (foreign, _) = insert(&text, 0, "Z");
    let (after, cs) = insert(&foreign, 3, "X");
    chain.push(&TextChange::new(&foreign, &after, &cs));
    assert!(chain.finish().is_err());
}

#[test]
fn identity_has_no_replacement() {
    let text = BufferText::from("abcde\n");
    let b = ChangeSetBuilder::new(text.end());
    assert!(cursor_replacement_at(&b.finish(), &text, co(3)).is_none());
}

#[test]
fn insert_only_region_at_head() {
    // "ab|cd" → "ab|Xcd": inserting with nothing deleted, head right at
    // the insertion point.
    let text = BufferText::from("abcd\n");
    let mut b = ChangeSetBuilder::new(text.end());
    b.retain_to(co(2));
    b.insert("X");
    let r = cursor_replacement_at(&b.finish(), &text, co(2)).expect("insert at head must match");
    assert_eq!(r, replacing(&text, (2, 2, 2), "X"));
}

#[test]
fn delete_and_insert_region_containing_head() {
    // "abcd" → "aXd": delete "bc" (old positions 1..3), insert "X". A
    // head inside the deleted span (2) reports the split around it.
    let text = BufferText::from("abcd\n");
    let mut b = ChangeSetBuilder::new(text.end());
    b.retain_to(co(1));
    b.delete_to(co(3));
    b.insert("X");
    let r = cursor_replacement_at(&b.finish(), &text, co(2))
        .expect("head inside the deleted span must match");
    assert_eq!(r, replacing(&text, (1, 2, 3), "X"));
}

#[test]
fn insert_then_delete_region_containing_head() {
    // "abcd" → "aXd": the *other* op order a replacement can take
    // (`invert`/`compose`/`indent` all emit insert-then-delete):
    // insert "X" at old position 1, then delete "bc" (old 1..3). A head
    // inside the deleted span (2) must still report the replacement
    // text, not an empty one.
    let text = BufferText::from("abcd\n");
    let mut b = ChangeSetBuilder::new(text.end());
    b.retain_to(co(1));
    b.insert("X");
    b.delete_to(co(3));
    let r = cursor_replacement_at(&b.finish(), &text, co(2))
        .expect("head inside the deleted span must match");
    assert_eq!(r, replacing(&text, (1, 2, 3), "X"));
}

#[test]
fn region_away_from_head_is_ignored() {
    // The edit lands at the start; head sits at the untouched end.
    let text = BufferText::from("abcd\n");
    let mut b = ChangeSetBuilder::new(text.end());
    b.delete_to(co(1));
    b.insert("X");
    assert!(cursor_replacement_at(&b.finish(), &text, co(4)).is_none());
}

/// The shape a completion's `additionalTextEdits` produces alongside its
/// own cursor edit: two edited regions in one delta. Only the one at
/// `head` is extracted; the other (document-absolute, or a different
/// cursor's own edit under a multi-cursor accept) is skipped.
#[test]
fn picks_the_region_at_head_and_skips_the_other() {
    let text = BufferText::from("abcdef\n");
    let mut b = ChangeSetBuilder::new(text.end());
    b.insert("// "); // an import, landing away from the cursor
    b.retain_to(co(2));
    b.delete_to(co(4));
    b.insert("XYZ"); // the accept's own edit, at the cursor
    let r =
        cursor_replacement_at(&b.finish(), &text, co(4)).expect("the region at head must match");
    assert_eq!(r, replacing(&text, (2, 4, 4), "XYZ"));
}
