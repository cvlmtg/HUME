use super::*;

#[test]
fn port_text_keeps_the_breaks_the_script_wrote_and_leaves_the_logged_messages() {
    let mut output = HeldOutput::default();
    output.write(Severity::Trace, "a\nb");
    output.log(Severity::Info, "note".into());
    assert_eq!(
        output.take_port_text(),
        [
            (Severity::Trace, "a\n".to_string()),
            (Severity::Trace, "b".to_string())
        ]
    );
    assert_eq!(
        output.take_messages(),
        [(Severity::Info, "note".to_string())]
    );
}

#[test]
fn a_line_ended_by_a_switch_of_port_has_no_break_in_the_port_text() {
    let mut output = HeldOutput::default();
    output.write(Severity::Trace, "a");
    output.write(Severity::Error, "e");
    assert_eq!(
        output.take_port_text(),
        [
            (Severity::Trace, "a".to_string()),
            (Severity::Error, "e".to_string())
        ]
    );
}

#[test]
fn a_message_logged_inside_a_line_comes_before_the_line() {
    let sequence = |output: &mut HeldOutput| {
        output.write(Severity::Trace, "a");
        output.log(Severity::Warning, "log".into());
        output.write(Severity::Trace, "b\n");
    };

    let mut output = HeldOutput::default();
    sequence(&mut output);
    assert_eq!(
        output.take_messages(),
        [
            (Severity::Warning, "log".to_string()),
            (Severity::Trace, "ab".to_string())
        ]
    );

    let mut output = HeldOutput::default();
    sequence(&mut output);
    assert_eq!(
        output.take_port_text(),
        [(Severity::Trace, "ab\n".to_string())]
    );
}
