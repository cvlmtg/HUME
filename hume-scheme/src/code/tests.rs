use super::*;

/// The slots a case's formals take, written out by hand in formals order.
struct Layout {
    required: &'static [usize],
    /// The value slot, then the supplied slot, of each optional positional.
    optional: &'static [(usize, usize)],
    /// The value slot, then the supplied slot, of each named formal.
    named: &'static [(usize, usize)],
    rest: Option<usize>,
    slots: usize,
}

/// Formals with two required and one optional positionals, an optional
/// named formal `#:k` and a required one `#:j`.
fn formals(named_first: bool, rest: bool) -> ExtendedFormals {
    ExtendedFormals::new(
        2,
        1,
        vec![
            NamedFormal {
                name: Symbol::LAMBDA,
                required: false,
            },
            NamedFormal {
                name: Symbol::IF,
                required: true,
            },
        ],
        named_first,
        rest,
    )
}

#[test]
fn extended_formals_take_their_slots_in_formals_order() {
    for (named_first, rest, layout) in [
        // (a b (c 1) #:k (k 2) #:j j)
        (
            false,
            false,
            Layout {
                required: &[0, 1],
                optional: &[(2, 3)],
                named: &[(4, 5), (6, 7)],
                rest: None,
                slots: 8,
            },
        ),
        // (a b (c 1) #:k (k 2) #:j j . r)
        (
            false,
            true,
            Layout {
                required: &[0, 1],
                optional: &[(2, 3)],
                named: &[(4, 5), (6, 7)],
                rest: Some(8),
                slots: 9,
            },
        ),
        // (#:k (k 2) #:j j a b (c 1))
        (
            true,
            false,
            Layout {
                required: &[4, 5],
                optional: &[(6, 7)],
                named: &[(0, 1), (2, 3)],
                rest: None,
                slots: 8,
            },
        ),
        // (#:k (k 2) #:j j a b (c 1) . r)
        (
            true,
            true,
            Layout {
                required: &[4, 5],
                optional: &[(6, 7)],
                named: &[(0, 1), (2, 3)],
                rest: Some(8),
                slots: 9,
            },
        ),
    ] {
        let formals = formals(named_first, rest);
        let case = format!("named first: {named_first}, rest: {rest}");
        let required: Vec<usize> = (0..formals.required)
            .map(|index| formals.required_slot(index))
            .collect();
        assert_eq!(required, layout.required, "{case}");
        let flagged = |slots: FlaggedSlots| (slots.value, slots.supplied);
        let optional: Vec<(usize, usize)> = (0..formals.optional)
            .map(|index| flagged(formals.optional_slots(index)))
            .collect();
        assert_eq!(optional, layout.optional, "{case}");
        let named: Vec<(usize, usize)> = (0..formals.named.len())
            .map(|index| flagged(formals.named_slots(index)))
            .collect();
        assert_eq!(named, layout.named, "{case}");
        assert_eq!(formals.rest_slot(), layout.rest, "{case}");
        assert_eq!(formals.slots(), layout.slots, "{case}");
    }
}
