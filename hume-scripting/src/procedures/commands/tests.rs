use super::*;

fn parsed<const N: usize>(
    args: [NativeArg; N],
) -> Result<(Count, bool, Option<CommandArg>), String> {
    parse_native_args(args.into(), || "(shown)".to_owned())
}

fn text(s: &str) -> NativeArg {
    NativeArg::Text(s.to_owned())
}

#[test]
fn no_arguments_are_a_count_of_one_without_extend_or_operand() {
    assert_eq!(parsed([]), Ok((Count::typed(1), false, None)));
}

#[test]
fn a_count_and_an_extend_flag_come_first() {
    assert_eq!(
        parsed([NativeArg::Int(3)]),
        Ok((Count::typed(3), false, None))
    );
    assert_eq!(
        parsed([NativeArg::Int(3), NativeArg::Bool(true)]),
        Ok((Count::typed(3), true, None))
    );
}

/// Zero is the script spelling of "no count typed".
#[test]
fn a_count_of_zero_is_the_untyped_count() {
    assert_eq!(
        parsed([NativeArg::Int(0)]),
        Ok((Count::UNTYPED, false, None))
    );
}

/// A count no keypress can produce is the script's mistake.
#[test]
fn a_negative_count_is_refused() {
    assert_eq!(
        parsed([NativeArg::Int(-7)]),
        Err("count must be 0 or more, got -7".to_owned())
    );
}

/// A script can pass any integer, so a count clamps to the ceiling the
/// keyboard's own count stops at.
#[test]
fn a_huge_count_is_clamped_as_a_typed_one_is() {
    let (count, _, _) = parsed([NativeArg::Int(i64::MAX)]).unwrap();
    assert_eq!(count, Count::typed(usize::MAX));
}

#[test]
fn a_trailing_string_or_char_is_the_operand() {
    assert_eq!(
        parsed([text("x")]),
        Ok((
            Count::typed(1),
            false,
            Some(CommandArg::Text("x".to_owned()))
        ))
    );
    assert_eq!(
        parsed([NativeArg::Char('x')]),
        Ok((Count::typed(1), false, Some(CommandArg::Char('x'))))
    );
    assert_eq!(
        parsed([NativeArg::Int(2), text("x")]),
        Ok((
            Count::typed(2),
            false,
            Some(CommandArg::Text("x".to_owned()))
        ))
    );
    assert_eq!(
        parsed([
            NativeArg::Int(2),
            NativeArg::Bool(true),
            NativeArg::Char('x')
        ]),
        Ok((Count::typed(2), true, Some(CommandArg::Char('x'))))
    );
}

#[test]
fn any_other_shape_is_refused_showing_the_arguments() {
    let refusal = Err(
        "native command args must be [count [extend]] then an optional string or char; got (shown)"
            .to_owned(),
    );
    assert_eq!(parsed([text("a"), text("b")]), refusal);
    assert_eq!(parsed([NativeArg::Other]), refusal);
    assert_eq!(parsed([NativeArg::Bool(true)]), refusal);
    assert_eq!(parsed([NativeArg::Int(1), NativeArg::Int(2)]), refusal);
}
