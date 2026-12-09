use super::*;

#[test]
fn register_arg_rejects_multi_char_name() {
    let err = register_arg("12").unwrap_err();
    assert!(
        err.to_string()
            .contains("expected a single-character register name"),
        "got: {err}"
    );
}

#[test]
fn register_arg_rejects_empty_name() {
    let err = register_arg("").unwrap_err();
    assert!(
        err.to_string()
            .contains("expected a single-character register name"),
        "got: {err}"
    );
}

#[test]
fn register_arg_accepts_digit_and_special_names() {
    for name in ["0", "9", "k", "c", "b"] {
        assert_eq!(register_arg(name).unwrap(), name.chars().next().unwrap());
    }
}

#[test]
fn register_arg_rejects_macro_and_search() {
    for name in ["q", "s"] {
        let err = register_arg(name).unwrap_err().to_string();
        assert!(
            err.contains(&format!("invalid register '{name}'")),
            "got: {err}"
        );
    }
}

#[test]
fn register_arg_message_lists_the_valid_registers() {
    let err = register_arg("x").unwrap_err().to_string();
    assert!(
        err.contains("invalid register 'x'; valid: 0-9, k, c, b"),
        "got: {err}"
    );
}

#[test]
fn register_name_agrees_with_register_arg() {
    for name in ["0", "9", "k", "c", "b", "q", "s", "f", "p", "ab", ""] {
        assert_eq!(register_name(name), register_arg(name).is_ok(), "{name:?}");
    }
}
